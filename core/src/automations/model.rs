use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;

use crate::model::{Entity, valid_key, valid_user_event_type};

pub const MAX_STEPS: usize = 32;
pub const MAX_NESTING: usize = 8;
pub const MAX_WAIT_SECS: f64 = 24.0 * 60.0 * 60.0;
pub const MAX_DATA: usize = 16 * 1024;
const RESERVED_SOURCES: [&str; 5] = ["core", "state", "device", "command", "plugin"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AutomationBody {
    pub when: When,
    #[serde(rename = "if", default, skip_serializing_if = "Option::is_none")]
    #[schema(rename = "if")]
    pub condition: Option<If>,
    #[serde(rename = "do")]
    #[schema(rename = "do")]
    pub steps: Vec<Do>,
    #[serde(default = "enabled")]
    #[schema(default = true)]
    pub enabled: bool,
}

fn enabled() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct When {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub above: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub below: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<Value>)]
    pub to: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<Object>)]
    pub data: Option<Map<String, Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct If {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub above: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub below: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<Value>)]
    pub to: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<TimeRange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(no_recursion)]
    pub all: Option<Vec<If>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(no_recursion)]
    pub any: Option<Vec<If>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(no_recursion)]
    pub not: Option<Box<If>>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TimeRange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Do {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<Object>)]
    pub data: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<f64>,
}

#[derive(Debug, PartialEq)]
pub struct Automation {
    pub id: String,
    pub trigger: Trigger,
    pub condition: Option<Condition>,
    pub steps: Vec<Step>,
}

#[derive(Debug, PartialEq)]
pub enum Trigger {
    State(StateTest),
    Event { kind: String, data: Map<String, Value> },
    Time(u16),
}

#[derive(Debug, PartialEq)]
pub struct StateTest {
    pub entity: String,
    pub field: Option<String>,
    pub test: Test,
}

#[derive(Debug, PartialEq)]
pub enum Test {
    Change,
    Above(f64),
    Below(f64),
    To(Value),
}

#[derive(Debug, PartialEq)]
pub enum Condition {
    State(StateTest),
    Time { after: Option<u16>, before: Option<u16> },
    All(Vec<Condition>),
    Any(Vec<Condition>),
    Not(Box<Condition>),
}

#[derive(Debug, PartialEq)]
pub enum Step {
    Command { entity: String, name: String, data: Value },
    Event { kind: String, data: Value },
    Wait(Duration),
}

type Result<T> = std::result::Result<T, String>;

impl AutomationBody {
    pub fn compile(&self, id: &str) -> Result<Automation> {
        if !valid_key(id) {
            return Err("id must be 1-64 of a-z, 0-9, _".into());
        }
        if self.steps.is_empty() || self.steps.len() > MAX_STEPS {
            return Err(format!("do needs 1 to {MAX_STEPS} steps"));
        }
        Ok(Automation {
            id: id.to_owned(),
            trigger: self.when.compile()?,
            condition: self.condition.as_ref().map(|c| c.compile(0)).transpose()?,
            steps: self.steps.iter().map(Do::compile).collect::<Result<_>>()?,
        })
    }
}

impl When {
    fn compile(&self) -> Result<Trigger> {
        let state_only = self.field.is_some() || self.above.is_some() || self.below.is_some() || self.to.is_some();
        match (&self.state, &self.event, &self.time) {
            (Some(entity), None, None) if self.data.is_none() => Ok(Trigger::State(state_test(
                entity,
                &self.field,
                self.above,
                self.below,
                &self.to,
                true,
            )?)),
            (None, Some(kind), None) if !state_only => {
                if !valid_trigger_event(kind) {
                    return Err(format!("event {kind} can't trigger an automation"));
                }
                let data = self.data.clone().unwrap_or_default();
                check_size(&Value::Object(data.clone()))?;
                Ok(Trigger::Event {
                    kind: kind.clone(),
                    data,
                })
            }
            (None, None, Some(time)) if !state_only && self.data.is_none() => Ok(Trigger::Time(minute(time)?)),
            _ => Err("when needs exactly one of state, event, time, with only its own keys".into()),
        }
    }
}

impl If {
    fn compile(&self, depth: usize) -> Result<Condition> {
        if depth >= MAX_NESTING {
            return Err(format!("conditions nest at most {MAX_NESTING} deep"));
        }
        let state_keys = self.field.is_some() || self.above.is_some() || self.below.is_some() || self.to.is_some();
        let set = [
            self.state.is_some(),
            self.time.is_some(),
            self.all.is_some(),
            self.any.is_some(),
            self.not.is_some(),
        ];
        if set.iter().filter(|s| **s).count() != 1 || (state_keys && self.state.is_none()) {
            return Err("each if needs exactly one of state, time, all, any, not, with only its own keys".into());
        }
        let list = |items: &Vec<If>| -> Result<Vec<Condition>> {
            if items.is_empty() || items.len() > MAX_STEPS {
                return Err(format!("all/any need 1 to {MAX_STEPS} conditions"));
            }
            items.iter().map(|c| c.compile(depth + 1)).collect()
        };
        if let Some(entity) = &self.state {
            return Ok(Condition::State(state_test(
                entity,
                &self.field,
                self.above,
                self.below,
                &self.to,
                false,
            )?));
        }
        if let Some(range) = &self.time {
            let after = range.after.as_deref().map(minute).transpose()?;
            let before = range.before.as_deref().map(minute).transpose()?;
            if after.is_none() && before.is_none() {
                return Err("time needs after or before".into());
            }
            return Ok(Condition::Time { after, before });
        }
        if let Some(items) = &self.all {
            return Ok(Condition::All(list(items)?));
        }
        if let Some(items) = &self.any {
            return Ok(Condition::Any(list(items)?));
        }
        match &self.not {
            Some(inner) => Ok(Condition::Not(Box::new(inner.compile(depth + 1)?))),
            None => Err("empty condition".into()),
        }
    }
}

impl Do {
    fn compile(&self) -> Result<Step> {
        match (&self.command, &self.event, self.wait) {
            (Some(entity), None, None) => {
                let Some(name) = &self.name else {
                    return Err("command needs a name".into());
                };
                let data = self.data.clone().unwrap_or_else(|| Value::Object(Map::new()));
                check_size(&data)?;
                Ok(Step::Command {
                    entity: entity.clone(),
                    name: name.clone(),
                    data,
                })
            }
            (None, Some(kind), None) if self.name.is_none() => {
                if !valid_user_event_type(kind) {
                    return Err("an automation can only fire user.<name> events".into());
                }
                let data = self.data.clone().unwrap_or_else(|| Value::Object(Map::new()));
                check_size(&data)?;
                Ok(Step::Event {
                    kind: kind.clone(),
                    data,
                })
            }
            (None, None, Some(secs)) if self.name.is_none() && self.data.is_none() => {
                if !(0.0..=MAX_WAIT_SECS).contains(&secs) {
                    return Err(format!("wait must be 0 to {MAX_WAIT_SECS} seconds"));
                }
                Ok(Step::Wait(Duration::from_secs_f64(secs)))
            }
            _ => Err("each step needs exactly one of command, event, wait, with only its own keys".into()),
        }
    }
}

fn state_test(
    entity: &str,
    field: &Option<String>,
    above: Option<f64>,
    below: Option<f64>,
    to: &Option<Value>,
    trigger: bool,
) -> Result<StateTest> {
    if entity.is_empty() || entity.len() > 256 {
        return Err("invalid entity id".into());
    }
    if field.as_deref().is_some_and(|f| !valid_key(f)) {
        return Err("invalid field".into());
    }
    let test = match (above, below, to) {
        (None, None, None) if trigger => Test::Change,
        (Some(v), None, None) if v.is_finite() => Test::Above(v),
        (None, Some(v), None) if v.is_finite() => Test::Below(v),
        (None, None, Some(v)) => {
            check_size(v)?;
            Test::To(v.clone())
        }
        _ => {
            return Err(if trigger {
                "state takes at most one of above, below, to".into()
            } else {
                "state condition needs exactly one of above, below, to".into()
            });
        }
    };
    Ok(StateTest {
        entity: entity.to_owned(),
        field: field.clone(),
        test,
    })
}

fn check_size(value: &Value) -> Result<()> {
    if value.to_string().len() > MAX_DATA {
        return Err("data too large".into());
    }
    Ok(())
}

fn valid_trigger_event(kind: &str) -> bool {
    kind.split_once('.')
        .is_some_and(|(source, name)| valid_key(source) && valid_key(name) && !RESERVED_SOURCES.contains(&source))
}

pub fn minute(time: &str) -> Result<u16> {
    let bad = || format!("time {time} is not HH:MM");
    let (h, m) = time.split_once(':').ok_or_else(bad)?;
    if h.len() != 2 || m.len() != 2 {
        return Err(bad());
    }
    let h: u16 = h.parse().map_err(|_| bad())?;
    let m: u16 = m.parse().map_err(|_| bad())?;
    if h > 23 || m > 59 {
        return Err(bad());
    }
    Ok(h * 60 + m)
}

fn value<'a>(entity: Option<&'a Value>, field: Option<&str>) -> &'a Value {
    let Some(entity) = entity.filter(|e| e.get("available") == Some(&Value::Bool(true))) else {
        return &Value::Null;
    };
    let state = entity.get("state").unwrap_or(&Value::Null);
    match field {
        Some(f) => state.get(f).unwrap_or(&Value::Null),
        None => state,
    }
}

fn entity_value<'a>(entity: Option<&'a Entity>, field: Option<&str>) -> &'a Value {
    let Some(entity) = entity.filter(|e| e.available) else {
        return &Value::Null;
    };
    match field {
        Some(f) => entity.state.get(f).unwrap_or(&Value::Null),
        None => &entity.state,
    }
}

pub fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

impl StateTest {
    pub fn crossed(&self, old: Option<&Value>, new: Option<&Value>) -> bool {
        let field = self.field.as_deref();
        let (old, new) = (value(old, field), value(new, field));
        match &self.test {
            Test::Change => !new.is_null() && !same(old, new),
            Test::Above(t) => matches!((old.as_f64(), new.as_f64()), (Some(o), Some(n)) if o <= *t && n > *t),
            Test::Below(t) => matches!((old.as_f64(), new.as_f64()), (Some(o), Some(n)) if o >= *t && n < *t),
            Test::To(t) => same(new, t) && !same(old, t),
        }
    }

    fn holds(&self, entity: Option<&Entity>) -> bool {
        let v = entity_value(entity, self.field.as_deref());
        match &self.test {
            Test::Change => false,
            Test::Above(t) => v.as_f64().is_some_and(|v| v > *t),
            Test::Below(t) => v.as_f64().is_some_and(|v| v < *t),
            Test::To(t) => same(v, t),
        }
    }
}

pub fn data_matches(want: &Map<String, Value>, data: &Value) -> bool {
    want.iter()
        .all(|(k, v)| data.get(k).is_some_and(|actual| same(actual, v)))
}

impl Condition {
    pub fn holds(&self, entities: &BTreeMap<String, Entity>, now: u16) -> bool {
        match self {
            Condition::State(t) => t.holds(entities.get(&t.entity)),
            Condition::Time { after, before } => match (after, before) {
                (Some(a), Some(b)) if a <= b => now >= *a && now < *b,
                (Some(a), Some(b)) => now >= *a || now < *b,
                (Some(a), None) => now >= *a,
                (None, Some(b)) => now < *b,
                (None, None) => true,
            },
            Condition::All(c) => c.iter().all(|c| c.holds(entities, now)),
            Condition::Any(c) => c.iter().any(|c| c.holds(entities, now)),
            Condition::Not(c) => !c.holds(entities, now),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(v: Value) -> Result<Automation> {
        serde_json::from_value::<AutomationBody>(v)
            .map_err(|e| e.to_string())?
            .compile("a")
    }

    fn entity(state: Value, available: bool) -> Value {
        json!({ "state": state, "available": available })
    }

    #[test]
    fn parses_the_design_example() {
        let a = parse(json!({
            "when": { "state": "x.thermostat", "field": "current", "above": 21 },
            "if": { "all": [ { "time": { "after": "06:00", "before": "23:00" } },
                             { "not": { "state": "x.window", "to": true } } ] },
            "do": [ { "command": "x.thermostat", "name": "set_mode", "data": { "mode": "off" } },
                    { "wait": 1.5 }, { "event": "user.heating_off" } ]
        }))
        .unwrap();
        assert!(matches!(
            a.trigger,
            Trigger::State(StateTest {
                test: Test::Above(21.0),
                ..
            })
        ));
        assert_eq!(a.steps[1], Step::Wait(Duration::from_millis(1500)));
    }

    #[test]
    fn rejects_unknown_keys_and_ambiguous_shapes() {
        let do_ok = json!([{ "event": "user.x" }]);
        for bad in [
            json!({ "when": { "state": "a.b" }, "do": do_ok, "extra": 1 }),
            json!({ "when": { "state": "a.b", "colour": 1 }, "do": do_ok }),
            json!({ "when": { "state": "a.b", "event": "x.y" }, "do": do_ok }),
            json!({ "when": { "event": "x.y", "above": 1 }, "do": do_ok }),
            json!({ "when": { "state": "a.b", "above": 1, "below": 2 }, "do": do_ok }),
            json!({ "when": { "event": "state.changed" }, "do": do_ok }),
            json!({ "when": { "event": "command.sent" }, "do": do_ok }),
            json!({ "when": { "time": "24:00" }, "do": do_ok }),
            json!({ "when": { "time": "7:00" }, "do": do_ok }),
            json!({ "when": { "time": "07:00" }, "do": [] }),
            json!({ "when": { "time": "07:00" }, "do": [{ "event": "esphome.x" }] }),
            json!({ "when": { "time": "07:00" }, "do": [{ "wait": 86401 }] }),
            json!({ "when": { "time": "07:00" }, "do": [{ "wait": -1 }] }),
            json!({ "when": { "time": "07:00" }, "do": [{ "command": "a.b" }] }),
            json!({ "when": { "time": "07:00" }, "do": [{ "wait": 1, "event": "user.x" }] }),
            json!({ "when": { "time": "07:00" }, "if": { "state": "a.b" }, "do": do_ok }),
            json!({ "when": { "time": "07:00" }, "if": { "time": {} }, "do": do_ok }),
            json!({ "when": { "time": "07:00" }, "if": { "all": [] }, "do": do_ok }),
            json!({ "when": { "time": "07:00" }, "if": { "not": { "time": { "after": "01:00" } }, "all": [] }, "do": do_ok }),
        ] {
            assert!(parse(bad.clone()).is_err(), "{bad}");
        }
        let steps: Vec<Value> = (0..=MAX_STEPS).map(|_| json!({ "wait": 0 })).collect();
        assert!(parse(json!({ "when": { "time": "07:00" }, "do": steps })).is_err());
        let mut nested = json!({ "time": { "after": "01:00" } });
        for _ in 0..MAX_NESTING {
            nested = json!({ "not": nested });
        }
        assert!(parse(json!({ "when": { "time": "07:00" }, "if": nested, "do": do_ok })).is_err());
        let body: AutomationBody = serde_json::from_value(json!({ "when": { "time": "07:00" }, "do": do_ok })).unwrap();
        assert!(body.compile("Bad Id").is_err());
    }

    #[test]
    fn above_and_below_fire_only_on_crossing() {
        let above = StateTest {
            entity: "e".into(),
            field: None,
            test: Test::Above(21.0),
        };
        let cross = |o: Value, n: Value| above.crossed(Some(&entity(o, true)), Some(&entity(n, true)));
        assert!(cross(json!(20), json!(22)));
        assert!(cross(json!(21), json!(21.5)));
        assert!(!cross(json!(22), json!(23)));
        assert!(!cross(json!(22), json!(20)));
        assert!(!cross(Value::Null, json!(22)));
        assert!(!above.crossed(Some(&entity(json!(20), false)), Some(&entity(json!(22), true))));
        assert!(!above.crossed(None, Some(&entity(json!(22), true))));

        let below = StateTest {
            entity: "e".into(),
            field: Some("current".into()),
            test: Test::Below(18.0),
        };
        let t = |o: f64, n: f64| {
            below.crossed(
                Some(&entity(json!({ "current": o }), true)),
                Some(&entity(json!({ "current": n }), true)),
            )
        };
        assert!(t(19.0, 17.5));
        assert!(!t(17.0, 16.0));
    }

    #[test]
    fn to_and_change() {
        let to = StateTest {
            entity: "e".into(),
            field: None,
            test: Test::To(json!(1)),
        };
        assert!(to.crossed(Some(&entity(json!(0), true)), Some(&entity(json!(1.0), true))));
        assert!(!to.crossed(Some(&entity(json!(1), true)), Some(&entity(json!(1), true))));
        let change = StateTest {
            entity: "e".into(),
            field: None,
            test: Test::Change,
        };
        assert!(change.crossed(Some(&entity(json!(false), true)), Some(&entity(json!(true), true))));
        assert!(!change.crossed(Some(&entity(json!(true), true)), Some(&entity(json!(true), false))));
    }

    #[test]
    fn time_condition_wraps_midnight() {
        let night = Condition::Time {
            after: Some(minute("22:00").unwrap()),
            before: Some(minute("06:00").unwrap()),
        };
        let none = BTreeMap::new();
        assert!(night.holds(&none, minute("23:30").unwrap()));
        assert!(night.holds(&none, minute("05:59").unwrap()));
        assert!(!night.holds(&none, minute("06:00").unwrap()));
        assert!(!night.holds(&none, minute("12:00").unwrap()));
        assert!(Condition::Not(Box::new(night)).holds(&none, minute("12:00").unwrap()));
    }

    #[test]
    fn event_data_is_a_subset_match() {
        let want = json!({ "event_type": "pressed" });
        let want = want.as_object().unwrap();
        assert!(data_matches(want, &json!({ "event_type": "pressed", "entity": "x" })));
        assert!(!data_matches(want, &json!({ "event_type": "held" })));
        assert!(!data_matches(want, &json!({})));
        assert!(data_matches(&Map::new(), &json!({})));
    }

    #[test]
    fn body_round_trips_without_nulls() {
        let raw =
            json!({ "when": { "event": "user.x", "data": { "a": 1 } }, "do": [{ "wait": 2.0 }], "enabled": false });
        let body: AutomationBody = serde_json::from_value(raw.clone()).unwrap();
        assert_eq!(serde_json::to_value(&body).unwrap(), raw);
    }
}
