use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use utoipa::ToSchema;

use crate::contract::LogLevel;
use crate::installer::{CallError, Installer, Policy, fetch_with};
use crate::logs::{CORE, CORE_VERSION, Log, Logs};
use crate::model::now_ms;
use crate::notifications::{Notice, Notifications};

const LATEST: &str = "https://api.github.com/repos/mizrael/casona/releases/latest";
const DOWNLOADS: &str = "https://github.com/mizrael/casona/releases/download";
const CHECK: Policy = Policy {
    hosts: &["api.github.com"],
    max_body: 512 * 1024,
    timeout: Duration::from_secs(30),
};
const BUNDLE: Policy = Policy {
    hosts: &[
        "github.com",
        "objects.githubusercontent.com",
        "release-assets.githubusercontent.com",
    ],
    max_body: 1024 * 1024,
    timeout: Duration::from_secs(60),
};
const SIGNATURE: Policy = Policy {
    max_body: 1024,
    ..BUNDLE
};
const CHECK_EVERY_MS: i64 = 60_000;
const RECENT: Duration = Duration::from_secs(600);
const AVAILABLE: &str = "update";
const RESULT: &str = "update.result";
const LINK: &str = "/settings/system/update";
const KEEP_SNAPSHOTS: usize = 2;
const MAX_STATUS: u64 = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u16, u16, u16);

impl Version {
    pub fn parse(text: &str) -> Option<Version> {
        let mut parts = text.strip_prefix('v').unwrap_or(text).split('.');
        let mut part = || -> Option<u16> {
            let p = parts.next()?;
            ((1..=3).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
                .then(|| p.parse().ok())
                .flatten()
        };
        let version = Version(part()?, part()?, part()?);
        parts.next().is_none().then_some(version)
    }

    pub fn current() -> Option<Version> {
        Version::parse(CORE_VERSION)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
}

fn release(body: &[u8]) -> Option<Version> {
    let r: Release = serde_json::from_slice(body).ok()?;
    let has = |name: &str| r.assets.iter().any(|a| a.name == name);
    (!r.draft && !r.prerelease && r.tag_name.starts_with('v') && has("casona.tar.gz") && has("casona.tar.gz.sig"))
        .then(|| Version::parse(&r.tag_name))
        .flatten()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStage {
    Verify,
    Download,
    Backup,
    Install,
    Restart,
    Rollback,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum UpdateOutcome {
    Updated,
    Failed,
    RolledBack,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRun {
    txn: String,
    from: String,
    to: Option<String>,
    stage: UpdateStage,
    percent: Option<u8>,
    result: Option<UpdateOutcome>,
    code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct UpdateRun {
    #[serde(skip)]
    pub txn: String,
    pub from: String,
    pub to: Option<String>,
    pub stage: UpdateStage,
    pub percent: Option<u8>,
    pub result: Option<UpdateOutcome>,
    pub code: Option<String>,
}

fn valid_code(code: &str) -> bool {
    (1..=32).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

fn parse_run(text: &[u8]) -> Option<UpdateRun> {
    let raw: RawRun = serde_json::from_slice(text).ok()?;
    let txn_ok = raw.txn.len() == 32 && raw.txn.bytes().all(|b| b.is_ascii_hexdigit());
    let to = match raw.to {
        Some(to) => Some(Version::parse(&to)?.to_string()),
        None => None,
    };
    let code_ok = raw.code.as_deref().is_none_or(valid_code);
    (txn_ok && code_ok && raw.percent.is_none_or(|p| p <= 100)).then_some(())?;
    Some(UpdateRun {
        txn: raw.txn,
        from: Version::parse(&raw.from)?.to_string(),
        to,
        stage: raw.stage,
        percent: raw.percent,
        result: raw.result,
        code: raw.code,
    })
}

fn read_run(path: &Path) -> Option<(UpdateRun, SystemTime)> {
    let file = std::fs::File::open(path).ok()?;
    let changed = file.metadata().ok()?.modified().ok()?;
    let mut text = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(file, MAX_STATUS), &mut text).ok()?;
    Some((parse_run(&text)?, changed))
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct UpdateStatus {
    pub current: String,
    pub latest: Option<String>,
    pub checked: Option<i64>,
    pub check_failed: bool,
    pub auto: bool,
    pub supported: bool,
    pub run: Option<UpdateRun>,
}

#[derive(sqlx::FromRow)]
struct Row {
    checked: Option<i64>,
    check_failed: bool,
    etag: Option<String>,
    latest: Option<String>,
    auto: bool,
    tried: Option<String>,
    reported: Option<String>,
}

struct Active {
    to: Version,
    previous: Option<String>,
    error: Option<String>,
    finished: Option<Instant>,
}

#[derive(Debug, PartialEq)]
pub enum StartError {
    Unsupported,
    NothingNewer,
    Busy,
}

pub struct Updates {
    pool: SqlitePool,
    installer: std::sync::Arc<Installer>,
    notifications: Notifications,
    logs: Logs,
    snapshots: PathBuf,
    status: PathBuf,
    active: Mutex<Option<Active>>,
}

fn visible(file: &(UpdateRun, SystemTime)) -> bool {
    Updates::unfinished(Some(file)) || (file.0.result.is_some() && file.1.elapsed().is_ok_and(|e| e < RECENT))
}

fn newer(latest: Option<&str>) -> Option<Version> {
    let latest = Version::parse(latest?)?;
    Version::current().is_some_and(|c| latest > c).then_some(latest)
}

impl Updates {
    pub fn new(
        pool: SqlitePool,
        installer: std::sync::Arc<Installer>,
        notifications: Notifications,
        logs: Logs,
        data: &Path,
    ) -> Option<Updates> {
        Some(Updates {
            status: installer.update_status_path()?,
            pool,
            installer,
            notifications,
            logs,
            snapshots: data.to_path_buf(),
            active: Mutex::default(),
        })
    }

    async fn row(&self) -> sqlx::Result<Row> {
        sqlx::query_as("SELECT checked, check_failed, etag, latest, auto, tried, reported FROM updates WHERE id = 1")
            .fetch_one(&self.pool)
            .await
    }

    pub async fn check(&self) -> sqlx::Result<Option<Version>> {
        let now = now_ms();
        let claimed =
            sqlx::query("UPDATE updates SET attempted = ? WHERE id = 1 AND (attempted IS NULL OR attempted <= ?)")
                .bind(now)
                .bind(now - CHECK_EVERY_MS)
                .execute(&self.pool)
                .await?
                .rows_affected();
        if claimed == 0 {
            return Ok(None);
        }
        let row = self.row().await?;
        let etag = row.latest.as_ref().and(row.etag.clone());
        match fetch_with(LATEST, Some((&etag, &None)), &CHECK).await {
            Ok(fetched) => {
                let (latest, etag) = match fetched.body {
                    None => (row.latest, fetched.etag.or(etag)),
                    Some(body) => (release(&body).map(|v| format!("v{v}")), fetched.etag),
                };
                sqlx::query("UPDATE updates SET checked = ?, check_failed = 0, etag = ?, latest = ? WHERE id = 1")
                    .bind(now_ms())
                    .bind(etag)
                    .bind(&latest)
                    .execute(&self.pool)
                    .await?;
                self.announce().await?;
                return Ok(newer(latest.as_deref()));
            }
            Err(e) => {
                sqlx::query("UPDATE updates SET check_failed = 1 WHERE id = 1")
                    .execute(&self.pool)
                    .await?;
                if !row.check_failed {
                    self.logs.write(Log::new(
                        CORE,
                        LogLevel::Warning,
                        format!("Update check failed · {}", e.code()),
                    ));
                }
            }
        }
        self.announce().await?;
        Ok(None)
    }

    async fn announce(&self) -> sqlx::Result<()> {
        match newer(self.row().await?.latest.as_deref()) {
            Some(version) => self.notifications.post(Notice::core(
                AVAILABLE,
                LogLevel::Info,
                "update_available",
                serde_json::json!({ "version": version.to_string() }),
                Some(LINK.into()),
            )),
            None => self.notifications.clear(AVAILABLE),
        }
        Ok(())
    }

    pub async fn set_auto(&self, auto: bool) -> sqlx::Result<()> {
        sqlx::query("UPDATE updates SET auto = ? WHERE id = 1")
            .bind(auto)
            .execute(&self.pool)
            .await
            .map(|_| ())
    }

    fn run(&self) -> Option<(UpdateRun, SystemTime)> {
        read_run(&self.status)
    }

    fn unfinished(run: Option<&(UpdateRun, SystemTime)>) -> bool {
        run.is_some_and(|(r, at)| r.result.is_none() && at.elapsed().is_ok_and(|e| e < Duration::from_secs(3600)))
    }

    pub async fn status(&self) -> sqlx::Result<UpdateStatus> {
        let row = self.row().await?;
        let file = self.run();
        let busy = Self::unfinished(file.as_ref())
            || self
                .active
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .is_some_and(|a| a.finished.is_none());
        let supported = busy || self.installer.state().await.is_ok_and(|s| s.updates);
        let run = {
            let active = self.active.lock().unwrap_or_else(|e| e.into_inner());
            let active = active
                .as_ref()
                .filter(|a| a.finished.is_none_or(|at| at.elapsed() < RECENT));
            match active {
                Some(a) if file.as_ref().map(|(r, _)| &r.txn) != a.previous.as_ref() => {
                    file.filter(visible).map(|(r, _)| r)
                }
                Some(a) => Some(UpdateRun {
                    txn: String::new(),
                    from: Version::current().map(|v| v.to_string()).unwrap_or_default(),
                    to: Some(a.to.to_string()),
                    stage: if a.error.is_some() {
                        UpdateStage::Done
                    } else {
                        UpdateStage::Verify
                    },
                    percent: None,
                    result: a.error.as_ref().map(|_| UpdateOutcome::Failed),
                    code: a.error.clone(),
                }),
                None => file.filter(visible).map(|(r, _)| r),
            }
        };
        Ok(UpdateStatus {
            current: CORE_VERSION.into(),
            latest: newer(row.latest.as_deref()).map(|v| v.to_string()),
            checked: row.checked,
            check_failed: row.check_failed,
            auto: row.auto,
            supported,
            run,
        })
    }

    pub async fn start(self: &std::sync::Arc<Self>, expected: Option<Version>) -> Result<Version, StartError> {
        let row = self.row().await.map_err(|_| StartError::Busy)?;
        let to = newer(row.latest.as_deref())
            .filter(|v| expected.is_none_or(|e| e == *v))
            .ok_or(StartError::NothingNewer)?;
        if !self.installer.state().await.is_ok_and(|s| s.updates) {
            return Err(StartError::Unsupported);
        }
        let file = self.run();
        let previous_txn = file.as_ref().map(|(r, _)| r.txn.clone());
        {
            let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
            if active.as_ref().is_some_and(|a| a.finished.is_none()) || Self::unfinished(file.as_ref()) {
                return Err(StartError::Busy);
            }
            *active = Some(Active {
                to,
                previous: previous_txn.clone(),
                error: None,
                finished: None,
            });
        }
        let this = self.clone();
        tokio::spawn(async move {
            let error = this.apply(to).await.err();
            let recorded = this.run().map(|(r, _)| r.txn) != previous_txn;
            if let Some(code) = error.as_ref().filter(|_| !recorded) {
                this.logs.write(Log::new(
                    CORE,
                    LogLevel::Error,
                    format!("Update to {to} failed · {code}"),
                ));
                this.notifications.post(Notice::core(
                    RESULT,
                    LogLevel::Error,
                    "update_failed",
                    serde_json::json!({ "version": to.to_string(), "from": CORE_VERSION, "code": code }),
                    Some(LINK.into()),
                ));
            }
            if let Some(a) = this.active.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                a.error = error;
                a.finished = Some(Instant::now());
            }
        });
        Ok(to)
    }

    async fn apply(&self, to: Version) -> Result<(), String> {
        let download = |name: &'static str, policy: &'static Policy| async move {
            let url = format!("{DOWNLOADS}/v{to}/{name}");
            fetch_with(&url, None, policy)
                .await
                .ok()
                .and_then(|f| f.body)
                .ok_or_else(|| "download_failed".to_owned())
        };
        let signature = download("casona.tar.gz.sig", &SIGNATURE).await?;
        let bundle = download("casona.tar.gz", &BUNDLE).await?;
        self.logs
            .write(Log::new(CORE, LogLevel::Info, format!("Updating to {to}")));
        self.installer
            .update(to, &signature, &bundle)
            .await
            .map_err(CallError::code)
    }

    pub async fn report(&self) -> sqlx::Result<()> {
        let Some((run, _)) = self.run() else {
            return Ok(());
        };
        let row = self.row().await?;
        let Some(result) = run.result else {
            return Ok(());
        };
        if row.reported.as_deref() == Some(run.txn.as_str()) {
            return Ok(());
        }
        sqlx::query("UPDATE updates SET reported = ? WHERE id = 1")
            .bind(&run.txn)
            .execute(&self.pool)
            .await?;
        let to = run.to.clone().unwrap_or_default();
        let (level, code, message) = match result {
            UpdateOutcome::Updated => (LogLevel::Info, "update_done", format!("Updated to {to}")),
            _ => (
                LogLevel::Error,
                "update_failed",
                format!(
                    "Update to {to} failed · {} · {} running",
                    run.code.as_deref().unwrap_or("internal"),
                    run.from
                ),
            ),
        };
        self.logs.write(Log::new(CORE, level, message));
        self.notifications.post(Notice::core(
            RESULT,
            level,
            code,
            serde_json::json!({ "version": to, "from": run.from, "code": run.code }),
            Some(LINK.into()),
        ));
        self.announce().await
    }

    pub fn prune_snapshots(&self) {
        let Ok(dir) = std::fs::read_dir(&self.snapshots) else {
            return;
        };
        let mut files: Vec<(SystemTime, PathBuf)> = dir
            .filter_map(Result::ok)
            .filter(|e| {
                let name = e.file_name();
                let name = name.to_string_lossy();
                name.starts_with("pre-update-") && name.ends_with(".db")
            })
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .collect();
        files.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        for (_, path) in files.into_iter().skip(KEEP_SNAPSHOTS) {
            let _ = std::fs::remove_file(path);
        }
    }

    async fn scheduled(self: &std::sync::Arc<Self>) -> sqlx::Result<()> {
        let found = self.check().await?;
        let row = self.row().await?;
        if let Some(to) = found
            && row.auto
            && row.tried != Some(format!("v{to}"))
            && self.start(Some(to)).await.is_ok()
        {
            sqlx::query("UPDATE updates SET tried = ? WHERE id = 1")
                .bind(format!("v{to}"))
                .execute(&self.pool)
                .await?;
        }
        Ok(())
    }

    pub fn spawn(self: std::sync::Arc<Self>) {
        self.prune_snapshots();
        let reporter = self.clone();
        tokio::spawn(async move {
            let _ = reporter.announce().await;
            loop {
                if let Err(e) = reporter.report().await {
                    tracing::warn!(error = %e, "update report failed");
                }
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
        });
        tokio::spawn(async move {
            let stale = self
                .row()
                .await
                .map(|r| r.checked.is_none_or(|at| now_ms() - at > 24 * 3600 * 1000))
                .unwrap_or(true);
            if stale {
                tokio::time::sleep(Duration::from_secs(rand::random_range(300..1800))).await;
                let _ = self.check().await;
            }
            loop {
                tokio::time::sleep(until_window(&jiff::ZonedDateTime::now(), rand::random_range(0..120))).await;
                if let Err(e) = self.scheduled().await {
                    tracing::warn!(error = %e, "update check failed");
                }
                tokio::time::sleep(Duration::from_secs(2 * 3600)).await;
            }
        });
    }
}

fn until_window(now: &jiff::ZonedDateTime, minute: i64) -> Duration {
    let at = |day: &jiff::ZonedDateTime| {
        day.with()
            .hour(3)
            .minute(0)
            .second(0)
            .subsec_nanosecond(0)
            .build()
            .ok()?
            .checked_add(jiff::Span::new().minutes(minute))
            .ok()
    };
    let target = at(now)
        .filter(|t| t > now)
        .or_else(|| now.tomorrow().ok().as_ref().and_then(at));
    target
        .and_then(|t| Duration::try_from(now.duration_until(&t)).ok())
        .unwrap_or(Duration::from_secs(24 * 3600))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_three_short_numbers() {
        assert_eq!(Version::parse("v0.10.0"), Some(Version(0, 10, 0)));
        assert_eq!(Version::parse("1.2.3"), Some(Version(1, 2, 3)));
        for bad in [
            "v1.2",
            "v1.2.3.4",
            "v1.2.3-rc1",
            "v1.2.3 ",
            "v1000.0.0",
            "v1..3",
            "",
            "v+1.2.3",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
        assert!(Version::parse("v0.10.0") > Version::parse("v0.9.9"));
    }

    #[test]
    fn only_full_signed_releases_count() {
        let body = |tag: &str, draft: bool, pre: bool, assets: &[&str]| {
            serde_json::to_vec(&serde_json::json!({
                "tag_name": tag, "draft": draft, "prerelease": pre, "body": "<script>",
                "assets": assets.iter().map(|n| serde_json::json!({"name": n, "size": 1})).collect::<Vec<_>>()
            }))
            .unwrap()
        };
        let both = ["casona.tar.gz", "casona.tar.gz.sig"];
        assert_eq!(release(&body("v0.2.0", false, false, &both)), Some(Version(0, 2, 0)));
        assert_eq!(release(&body("v0.2.0", true, false, &both)), None);
        assert_eq!(release(&body("v0.2.0", false, true, &both)), None);
        assert_eq!(release(&body("v0.2.0", false, false, &["casona.tar.gz"])), None);
        assert_eq!(release(&body("0.2.0", false, false, &both)), None);
        assert_eq!(release(b"not json"), None);
    }

    #[test]
    fn progress_file_is_read_strictly() {
        let good = br#"{"txn":"0123456789abcdef0123456789abcdef","from":"v0.1.0","to":"v0.2.0","stage":"download","percent":40,"result":null,"code":null}"#;
        let run = parse_run(good).unwrap();
        assert_eq!(
            (run.from.as_str(), run.to.as_deref(), run.stage),
            ("0.1.0", Some("0.2.0"), UpdateStage::Download)
        );
        for bad in [
            r#"{"txn":"x","from":"v0.1.0","to":null,"stage":"verify","percent":null,"result":null,"code":null}"#,
            r#"{"txn":"0123456789abcdef0123456789abcdef","from":"v0.1.0","to":null,"stage":"verify","percent":101,"result":null,"code":null}"#,
            r#"{"txn":"0123456789abcdef0123456789abcdef","from":"v0.1.0","to":null,"stage":"verify","percent":null,"result":"failed","code":"<b>"}"#,
            r#"{"txn":"0123456789abcdef0123456789abcdef","from":"v0.1.0","to":null,"stage":"x","percent":null,"result":null,"code":null}"#,
            r#"{"txn":"0123456789abcdef0123456789abcdef","from":"v0.1.0","to":null,"stage":"verify","percent":null,"result":null,"code":null,"x":1}"#,
        ] {
            assert_eq!(parse_run(bad.as_bytes()), None, "{bad}");
        }
    }

    #[test]
    fn nightly_check_lands_between_three_and_five() {
        let at = |h: i8, m: i8| {
            jiff::civil::date(2026, 12, 18)
                .at(h, m, 0, 0)
                .in_tz("Europe/Rome")
                .unwrap()
        };
        assert_eq!(until_window(&at(2, 0), 30), Duration::from_secs(90 * 60));
        assert_eq!(until_window(&at(4, 0), 30), Duration::from_secs(23 * 3600 + 30 * 60));
        assert_eq!(until_window(&at(3, 30), 0), Duration::from_secs(23 * 3600 + 30 * 60));
    }
}
