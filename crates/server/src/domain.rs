use evaluator::{FlagConfig, Operator, Rollout, Rule, Value};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::app_error::AppError;

const MAX_ROLLOUT: u16 = 10_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum EventPayload {
    FlagCreated { enabled: bool, rules: Vec<Rule>, default: Value },
    FlagEnabled,
    FlagDisabled,
    FlagArchived,
    FlagRulesUpdated { rules: Vec<Rule>, default: Value },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DomainEvent {
    pub key: String,
    pub actor: String,
    pub payload: EventPayload,
    pub occurred_at: i64,
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is before 1970")
        .as_millis() as i64
}

fn validate_key(raw: &str) -> Result<(), AppError> {
    if raw.is_empty() || raw.len() > 64 {
        return Err(AppError::InvalidKey("must be 1-64 characters"));
    }

    if raw == "new" {
        return Err(AppError::InvalidKey("must not be \"new\""));
    }

    let alnum = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    if !raw
        .chars()
        .all(|c| alnum(c) || matches!(c, '.' | '_' | '-'))
    {
        return Err(AppError::InvalidKey(
            "only a-z, 0-9, '.', '_' and '-' are allowed",
        ));
    }
    if !raw.starts_with(alnum) || !raw.ends_with(alnum) {
        return Err(AppError::InvalidKey(
            "must start and end with a letter or digit",
        ));
    }

    Ok(())
}

fn validate_rules(rules: &[Rule]) -> Result<(), AppError> {
    for (i, rule) in rules.iter().enumerate() {
        if let Rollout::Percentage(rollout) = rule.rollout
            && rollout > MAX_ROLLOUT
        {
            return Err(AppError::InvalidRules(format!(
                "rule {i}: rollout must be 0..={MAX_ROLLOUT}"
            )));
        }

        for condition in &rule.conditions {
            if condition.attribute.trim().is_empty() {
                return Err(AppError::InvalidRules(format!(
                    "rule {i}: attribute must not be empty"
                )));
            }

            match &condition.operator {
                Operator::In(list) if list.is_empty() => {
                    return Err(AppError::InvalidRules(format!(
                        "rule {i}: 'in' needs at least one value"
                    )));
                }
                Operator::Contains(part) if part.is_empty() => {
                    return Err(AppError::InvalidRules(format!(
                        "rule {i}: 'contains' must not be empty"
                    )));
                }
                _ => {}
            }
        }
    }

    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FlagStatus {
    Enabled,
    Disabled,
    Archived,
}

impl FlagStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            FlagStatus::Enabled => "enabled",
            FlagStatus::Disabled => "disabled",
            FlagStatus::Archived => "archived",
        }
    }
}

impl TryFrom<&str> for FlagStatus {
    type Error = String;

    fn try_from(value: &str) -> std::result::Result<Self, Self::Error> {
        match value {
            "enabled" => Ok(FlagStatus::Enabled),
            "disabled" => Ok(FlagStatus::Disabled),
            "archived" => Ok(FlagStatus::Archived),
            other => Err(format!("unknown flag status: {other}")),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Flag {
    key: String,
    status: FlagStatus,
    updated_at: i64,
    rules: Vec<Rule>,
    default: Value,
}

impl Flag {
    pub fn create(key: String, actor: String) -> Result<(Self, DomainEvent), AppError> {
        validate_key(&key)?;

        let flag = Self {
            key,
            status: FlagStatus::Disabled,
            rules: Vec::new(),
            default: Value::Bool(false),
            updated_at: now_ms(),
        };

        let event = flag.event(
            actor,
            EventPayload::FlagCreated {
                enabled: false,
                rules: Vec::new(),
                default: Value::Bool(false),
            },
        );

        Ok((flag, event))
    }

    pub fn enable(&mut self, actor: String) -> Result<Option<DomainEvent>, AppError> {
        match self.status {
            FlagStatus::Enabled => Ok(None),
            FlagStatus::Disabled => {
                self.status = FlagStatus::Enabled;
                self.updated_at = now_ms();

                let event = self.event(actor, EventPayload::FlagEnabled);

                Ok(Some(event))
            }
            FlagStatus::Archived => Err(AppError::Archived),
        }
    }

    pub fn disable(&mut self, actor: String) -> Result<Option<DomainEvent>, AppError> {
        match self.status {
            FlagStatus::Enabled => {
                self.status = FlagStatus::Disabled;
                self.updated_at = now_ms();

                let event = self.event(actor, EventPayload::FlagDisabled);

                Ok(Some(event))
            }
            FlagStatus::Disabled => Ok(None),
            FlagStatus::Archived => Err(AppError::Archived),
        }
    }

    pub fn archive(&mut self, actor: String) -> Option<DomainEvent> {
        match self.status {
            FlagStatus::Enabled | FlagStatus::Disabled => {
                self.status = FlagStatus::Archived;
                self.updated_at = now_ms();

                let event = self.event(actor, EventPayload::FlagArchived);

                Some(event)
            }
            FlagStatus::Archived => None,
        }
    }

    pub fn set_rules(
        &mut self,
        rules: Vec<Rule>,
        default: Value,
        actor: String,
    ) -> Result<Option<DomainEvent>, AppError> {
        if self.is_archived() {
            return Err(AppError::Archived);
        }

        validate_rules(&rules)?;

        if self.rules == rules && self.default == default {
            return Ok(None);
        }

        self.rules = rules;
        self.default = default;
        self.updated_at = now_ms();

        let event = self.event(
            actor,
            EventPayload::FlagRulesUpdated {
                rules: self.rules.clone(),
                default: self.default.clone(),
            },
        );

        Ok(Some(event))
    }

    pub(crate) fn restore(
        key: String,
        status: FlagStatus,
        updated_at: i64,
        rules: Vec<Rule>,
        default: Value,
    ) -> Self {
        Self {
            key,
            status,
            rules,
            default,
            updated_at,
        }
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn status(&self) -> FlagStatus {
        self.status
    }

    pub fn updated_at(&self) -> i64 {
        self.updated_at
    }

    pub fn rules(&self) -> &Vec<Rule> {
        &self.rules
    }

    pub fn default(&self) -> &Value {
        &self.default
    }

    pub fn is_archived(&self) -> bool {
        self.status() == FlagStatus::Archived
    }

    pub fn can_enable(&self) -> bool {
        self.status() == FlagStatus::Disabled
    }

    pub fn can_disable(&self) -> bool {
        self.status() == FlagStatus::Enabled
    }

    pub fn can_archive(&self) -> bool {
        !self.is_archived()
    }

    pub fn to_config(&self) -> Option<FlagConfig> {
        if self.is_archived() {
            return None;
        }

        Some(FlagConfig { 
            key: self.key().to_owned(), 
            enabled: self.status == FlagStatus::Enabled,
            rules: self.rules.clone(), default: self.default.to_owned() 
        })
    }

    fn event(&self, actor: String, payload: EventPayload) -> DomainEvent {
        DomainEvent {
            key: self.key.to_owned(),
            actor,
            payload,
            occurred_at: self.updated_at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use evaluator::{Condition, Operator, Rollout};

    const ACTOR: &str = "test";

    fn new_flag() -> Flag {
        Flag::create("checkout".to_owned(), ACTOR.to_owned()).unwrap().0
    }

    fn rule(rollout: Rollout, conditions: Vec<Condition>) -> Rule {
        Rule { conditions, rollout, value: Value::Bool(true) }
    }

    fn set(flag: &mut Flag, rules: Vec<Rule>) -> Result<Option<DomainEvent>, AppError> {
        flag.set_rules(rules, Value::Bool(false), ACTOR.to_owned())
    }

    #[test]
    fn rejects_rollout_above_limit() {
        let result = set(&mut new_flag(), vec![rule(Rollout::Percentage(10_001), vec![])]);
        assert!(matches!(result, Err(AppError::InvalidRules(_))));
    }

    #[test]
    fn accepts_rollout_at_limit() {
        let result = set(&mut new_flag(), vec![rule(Rollout::Percentage(10_000), vec![])]);
        assert!(matches!(result, Ok(Some(_))));
    }

    #[test]
    fn rejects_empty_in_list() {
        let condition = Condition {
            attribute: "country".to_owned(),
            operator: Operator::In(vec![]),
        };
        let result = set(&mut new_flag(), vec![rule(Rollout::All, vec![condition])]);
        assert!(matches!(result, Err(AppError::InvalidRules(_))));
    }

    #[test]
    fn same_rules_are_a_noop() {
        let mut flag = new_flag();
        let rules = vec![rule(Rollout::Percentage(5_000), vec![])];

        assert!(set(&mut flag, rules.clone()).unwrap().is_some());
        assert!(set(&mut flag, rules).unwrap().is_none());
    }

    #[test]
    fn archived_flag_rejects_rules() {
        let mut flag = new_flag();
        flag.archive(ACTOR.to_owned());

        assert!(matches!(set(&mut flag, vec![]), Err(AppError::Archived)));
    }
}