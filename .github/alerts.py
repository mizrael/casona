import json
import os
import re
import sys
import time


def check(reports, key, now):
    if not key:
        return "warning", "no pinned service image"
    if not isinstance(reports, dict):
        return "warning", "invalid CASONA_ALERTS"
    if not reports:
        return "warning", "CASONA_ALERTS missing or empty"
    if key not in reports:
        return "warning", "no matching report"
    report = reports[key]
    if report is None:
        return "warning", "provider inaccessible"
    if not isinstance(report, dict):
        return "warning", "invalid report"
    for field in ("as_of", "high", "critical"):
        if type(report.get(field)) is not int or report[field] < 0:
            return "warning", "invalid report"
    if not 0 <= now - report["as_of"] < 86400:
        return "warning", "stale or future report"
    level = "error" if report["high"] or report["critical"] else "notice"
    return level, f"{report['high']} high, {report['critical']} critical"


def main(repository, services, snapshots, summary):
    sources = {"Dependabot (repository-wide, not a PR diff)": repository}
    for name in ("go2rtc", "mosquitto"):
        service = services.get(name) or {}
        image = str(service.get("image", ""))
        if "build" in service or not re.fullmatch(r"[^@\s]+@sha256:[0-9a-f]{64}", image):
            image = None
        sources[f"Docker Scout ({name})"] = image

    try:
        reports = json.loads(snapshots or "{}")
    except json.JSONDecodeError:
        reports = None

    now = int(time.time())
    failed = False
    print("### Existing alert snapshots\n", file=summary)
    for label, key in sources.items():
        level, result = check(reports, key, now)
        if level == "warning":
            result = f"not assessed ({result})"
        print(f"::{level}::{label}: {result}")
        print(f"- {label}: {result}", file=summary)
        failed |= level == "error"
    print("\nOther images, including local builds, are not assessed.", file=summary)
    return failed


if __name__ == "__main__":
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as summary:
        sys.exit(
            main(
                os.environ["GITHUB_REPOSITORY"],
                json.load(sys.stdin),
                os.environ["CASONA_ALERTS"],
                summary,
            )
        )
