use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// The value a flag evaluates to. Only `Bool` for now; other types will come
/// with the variations stage.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Bool(bool),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "op", content = "value", rename_all = "snake_case")]
pub enum Operator {
    Eq(String),
    In(Vec<String>),
    Contains(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Condition {
    pub attribute: String,
    pub operator: Operator,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rollout {
    All,
    Percentage(u16),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Rule {
    /// All conditions must match (AND). An empty list matches everyone.
    pub conditions: Vec<Condition>,
    /// Which share of matching users gets the value. `Percentage` is in basis
    /// points (0..=10_000) and requires a `user_id`; `All` does not.
    pub rollout: Rollout,
    pub value: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlagConfig {
    pub key: String,
    pub enabled: bool,
    /// Order matters: the first matching rule wins.
    pub rules: Vec<Rule>,
    /// Returned when the flag is enabled but no rule matches.
    pub default: Value,
    // Returned when the flag is disabled.
    // pub off: Value,
}

#[derive(Debug, Clone, Default)]
pub struct EvalContext {
    pub user_id: Option<String>,
    pub attributes: HashMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Off,
    Rule(usize),
    Default,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Evaluation {
    pub value: Value,
    pub reason: Reason,
}

pub fn evaluate(flag: &FlagConfig, ctx: &EvalContext) -> Evaluation {
    if !flag.enabled {
        return Evaluation {
            value: Value::Bool(false),
            reason: Reason::Off,
        };
    }

    for (index, rule) in flag.rules.iter().enumerate() {
        if rule_matches(&flag.key, rule, ctx) {
            return Evaluation {
                value: rule.value.clone(),
                reason: Reason::Rule(index),
            };
        }
    }

    Evaluation {
        value: flag.default.clone(),
        reason: Reason::Default,
    }
}

fn rule_matches(flag_key: &str, rule: &Rule, ctx: &EvalContext) -> bool {
    if !rule.conditions.iter().all(|c| condition_matches(c, ctx)) {
        return false;
    }

    match rule.rollout {
        Rollout::All => true,
        Rollout::Percentage(value) => match &ctx.user_id {
            Some(user_id) => bucket(flag_key, user_id) < u32::from(value),
            None => false,
        },
    }
}

fn condition_matches(condition: &Condition, ctx: &EvalContext) -> bool {
    let Some(actual) = ctx.attributes.get(&condition.attribute) else {
        return false;
    };

    match &condition.operator {
        Operator::Eq(expected) => actual == expected,
        Operator::In(list) => list.iter().any(|v| v == actual),
        Operator::Contains(part) => actual.contains(part.as_str()),
    }
}

/// The user's bucket (0..10_000) for a given flag.
///
/// This is a contract between the server and all SDKs: the algorithm must never
/// change, otherwise users would move between buckets.
/// Uses FNV-1a 64 plus the murmur3 finalizer (fmix64) to distribute the low
/// bits evenly.
/// The ':' separator is safe because a flag key cannot contain it.
pub fn bucket(flag_key: &str, user_id: &str) -> u32 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in flag_key.bytes().chain([b':']).chain(user_id.bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }

    hash ^= hash >> 33;
    hash = hash.wrapping_mul(0xff51_afd7_ed55_8ccd);
    hash ^= hash >> 33;
    hash = hash.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    hash ^= hash >> 33;

    (hash % 10_000) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flag(rules: Vec<Rule>) -> FlagConfig {
        FlagConfig {
            key: "new-checkout".to_owned(),
            enabled: true,
            rules,
            default: Value::Bool(false),
            off: Value::Bool(false),
        }
    }

    fn rule(conditions: Vec<Condition>, rollout: Rollout) -> Rule {
        Rule {
            conditions,
            rollout,
            value: Value::Bool(true),
        }
    }

    fn cond(attribute: &str, operator: Operator) -> Condition {
        Condition {
            attribute: attribute.to_owned(),
            operator,
        }
    }

    fn ctx(user_id: Option<&str>, attrs: &[(&str, &str)]) -> EvalContext {
        EvalContext {
            user_id: user_id.map(str::to_owned),
            attributes: attrs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    #[test]
    fn disabled_flag_returns_off_and_ignores_rules() {
        let mut f = flag(vec![rule(vec![], Rollout::All)]);
        f.enabled = false;

        let result = evaluate(&f, &ctx(None, &[]));
        assert_eq!(result.reason, Reason::Off);
        assert_eq!(result.value, Value::Bool(false));
    }

    #[test]
    fn no_rules_returns_default() {
        let result = evaluate(&flag(vec![]), &ctx(None, &[]));
        assert_eq!(result.reason, Reason::Default);
    }

    #[test]
    fn empty_conditions_match_everyone() {
        let result = evaluate(&flag(vec![rule(vec![], Rollout::All)]), &ctx(None, &[]));
        assert_eq!(result.reason, Reason::Rule(0));
        assert_eq!(result.value, Value::Bool(true));
    }

    #[test]
    fn first_matching_rule_wins() {
        let f = flag(vec![
            rule(
                vec![cond("country", Operator::Eq("pl".into()))],
                Rollout::All,
            ),
            rule(vec![cond("plan", Operator::Eq("pro".into()))], Rollout::All),
            rule(vec![], Rollout::All),
        ]);

        let result = evaluate(&f, &ctx(None, &[("country", "ua"), ("plan", "pro")]));
        assert_eq!(result.reason, Reason::Rule(1));
    }

    #[test]
    fn all_conditions_must_match() {
        let f = flag(vec![rule(
            vec![
                cond("country", Operator::Eq("ua".into())),
                cond("plan", Operator::Eq("pro".into())),
            ],
            Rollout::All,
        )]);

        let result = evaluate(&f, &ctx(None, &[("country", "ua"), ("plan", "free")]));
        assert_eq!(result.reason, Reason::Default);
    }

    #[test]
    fn operators() {
        let c = ctx(None, &[("email", "dev@flagengine.io"), ("country", "ua")]);

        assert!(condition_matches(
            &cond("country", Operator::Eq("ua".into())),
            &c
        ));
        assert!(!condition_matches(
            &cond("country", Operator::Eq("UA".into())),
            &c
        ));
        assert!(condition_matches(
            &cond("country", Operator::In(vec!["pl".into(), "ua".into()])),
            &c
        ));
        assert!(!condition_matches(
            &cond("country", Operator::In(vec![])),
            &c
        ));
        assert!(condition_matches(
            &cond("email", Operator::Contains("@flagengine.io".into())),
            &c
        ));
    }

    #[test]
    fn missing_attribute_does_not_match() {
        let c = ctx(None, &[]);
        assert!(!condition_matches(
            &cond("country", Operator::Eq("ua".into())),
            &c
        ));
    }

    #[test]
    fn rollout_bounds() {
        let c = ctx(Some("user-1"), &[]);
        assert_eq!(
            evaluate(&flag(vec![rule(vec![], Rollout::Percentage(0))]), &c).reason,
            Reason::Default
        );
        assert_eq!(
            evaluate(&flag(vec![rule(vec![], Rollout::Percentage(10_000))]), &c).reason,
            Reason::Rule(0)
        );
    }

    #[test]
    fn rollout_without_user_id_does_not_match() {
        let f = flag(vec![rule(vec![], Rollout::Percentage(10_000))]);
        assert_eq!(evaluate(&f, &ctx(None, &[])).reason, Reason::Default);
    }

    #[test]
    fn bucket_is_stable_and_depends_on_flag_key() {
        assert_eq!(bucket("a", "user-1"), bucket("a", "user-1"));

        let differs = (0..100).any(|i| {
            let user = format!("user-{i}");
            bucket("a", &user) != bucket("b", &user)
        });
        assert!(differs);
    }

    #[test]
    fn rollout_distribution_is_close_to_percent() {
        let f = flag(vec![rule(vec![], Rollout::Percentage(5_000))]);
        let enabled = (0..10_000)
            .filter(|i| {
                let c = ctx(Some(&format!("user-{i}")), &[]);
                evaluate(&f, &c).value == Value::Bool(true)
            })
            .count();

        assert!((4_800..=5_200).contains(&enabled), "enabled = {enabled}");
    }

    #[test]
    fn value_json_roundtrip() {
        assert_eq!(serde_json::to_string(&Value::Bool(true)).unwrap(), "true");
        assert_eq!(
            serde_json::from_str::<Value>("false").unwrap(),
            Value::Bool(false)
        );
        assert!(serde_json::from_str::<Value>("\"x\"").is_err());
    }

    #[test]
    fn rules_json_format_is_stable() {
        let json = r#"[{
            "conditions": [{ "attribute": "country", "operator": { "op": "in", "value": ["UA"] } }],
            "rollout": { "percentage": 5000 },
            "value": true
        }]"#;

        let rules: Vec<Rule> = serde_json::from_str(json).unwrap();
        let expected: serde_json::Value = serde_json::from_str(json).unwrap();

        assert_eq!(serde_json::to_value(&rules).unwrap(), expected);
    }
}
