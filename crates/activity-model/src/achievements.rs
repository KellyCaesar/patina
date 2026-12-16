//! Pure achievement definitions and progress evaluation.
//!
//! Rules live in a static table. Evaluation is additive and idempotent: the
//! caller persists the returned progress and unlocks an achievement once when
//! progress first reaches its target.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AchievementKind {
    Cumulative,
    Moment,
    Habit,
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    FirstRun,
    TotalKeys,
    TotalClicks,
    MouseMetres,
    Shortcut(&'static str),
    UsedBetween(u8, u8),
    DaysTogether,
    DayStreak,
    UsedOnDate(u8, u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AchievementDef {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub kind: AchievementKind,
    pub target: i64,
    pub unit: &'static str,
    pub rule: Rule,
}

const fn cumulative(
    id: &'static str,
    name: &'static str,
    description: &'static str,
    target: i64,
    unit: &'static str,
    rule: Rule,
) -> AchievementDef {
    AchievementDef {
        id,
        name,
        description,
        kind: AchievementKind::Cumulative,
        target,
        unit,
        rule,
    }
}

/// Initial batch of achievements spanning cumulative, moment, habit and hidden rules.
pub const ACHIEVEMENTS: [AchievementDef; 10] = [
    cumulative(
        "first_signal",
        "初次回响",
        "第一次打开 Patina",
        1,
        "次",
        Rule::FirstRun,
    ),
    cumulative(
        "million_keys",
        "千锤百炼",
        "累计按键 100 万次",
        1_000_000,
        "次",
        Rule::TotalKeys,
    ),
    cumulative(
        "marathon_mouse",
        "跑完马拉松",
        "鼠标累计移动 42.195 公里",
        42_195,
        "米",
        Rule::MouseMetres,
    ),
    cumulative(
        "ten_thousand_clicks",
        "点击达人",
        "累计点击鼠标 1 万次",
        10_000,
        "次",
        Rule::TotalClicks,
    ),
    cumulative(
        "undo_master",
        "后悔药大师",
        "Ctrl+Z 累计 1 万次",
        10_000,
        "次",
        Rule::Shortcut("Ctrl+Z"),
    ),
    cumulative(
        "old_friend",
        "老朋友",
        "与 Patina 相处 365 天",
        365,
        "天",
        Rule::DaysTogether,
    ),
    AchievementDef {
        id: "night_owl",
        name: "夜猫子",
        description: "凌晨 3 点后仍在使用",
        kind: AchievementKind::Moment,
        target: 1,
        unit: "次",
        rule: Rule::UsedBetween(3, 4),
    },
    AchievementDef {
        id: "early_bird",
        name: "早鸟",
        description: "清晨 6 点前已开始使用",
        kind: AchievementKind::Moment,
        target: 1,
        unit: "次",
        rule: Rule::UsedBetween(0, 6),
    },
    AchievementDef {
        id: "seven_day_streak",
        name: "七日连胜",
        description: "连续 7 天留下使用记录",
        kind: AchievementKind::Habit,
        target: 7,
        unit: "天",
        rule: Rule::DayStreak,
    },
    AchievementDef {
        id: "programmer_day",
        name: "1024 之约",
        description: "在 10 月 24 日使用 Patina",
        kind: AchievementKind::Hidden,
        target: 1,
        unit: "次",
        rule: Rule::UsedOnDate(10, 24),
    },
];

/// Facts collected from local history for one evaluation pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AchievementFacts {
    pub total_keys: i64,
    pub total_clicks: i64,
    pub mouse_mm: i64,
    pub days_together: i64,
    pub longest_streak: i64,
    pub used_hours: [bool; 24],
    pub used_month_day: Vec<(u8, u32)>,
    pub shortcuts: Vec<(&'static str, i64)>,
}

/// Current progress for `def`, capped at its target and never negative.
pub fn progress(def: &AchievementDef, facts: &AchievementFacts) -> i64 {
    let raw = match def.rule {
        Rule::FirstRun => 1,
        Rule::TotalKeys => facts.total_keys,
        Rule::TotalClicks => facts.total_clicks,
        Rule::MouseMetres => facts.mouse_mm / 1000,
        Rule::Shortcut(name) => facts
            .shortcuts
            .iter()
            .find(|(combo, _)| *combo == name)
            .map_or(0, |(_, count)| *count),
        Rule::UsedBetween(from, to) => {
            i64::from((from..to).any(|hour| facts.used_hours[usize::from(hour)]))
        }
        Rule::DaysTogether => facts.days_together,
        Rule::DayStreak => facts.longest_streak,
        Rule::UsedOnDate(month, day) => i64::from(facts.used_month_day.contains(&(month, day))),
    };
    raw.clamp(0, def.target)
}

/// All definitions whose current progress reaches their target.
pub fn unlocked(facts: &AchievementFacts) -> Vec<&'static str> {
    ACHIEVEMENTS
        .iter()
        .filter(|def| progress(def, facts) >= def.target)
        .map(|def| def.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(id: &str) -> &'static AchievementDef {
        ACHIEVEMENTS.iter().find(|entry| entry.id == id).unwrap()
    }

    #[test]
    fn definitions_expose_stable_unique_ids_and_kinds() {
        for (index, entry) in ACHIEVEMENTS.iter().enumerate() {
            assert!(!entry.id.is_empty());
            assert!(ACHIEVEMENTS[index + 1..]
                .iter()
                .all(|other| other.id != entry.id));
            assert!(entry.target > 0);
        }
        assert!(ACHIEVEMENTS
            .iter()
            .any(|entry| entry.kind == AchievementKind::Hidden));
        assert!(ACHIEVEMENTS
            .iter()
            .any(|entry| entry.kind == AchievementKind::Moment));
        assert!(ACHIEVEMENTS
            .iter()
            .any(|entry| entry.kind == AchievementKind::Habit));
    }

    #[test]
    fn progress_is_capped_for_cumulative_rules() {
        let mut facts = AchievementFacts::default();
        assert_eq!(progress(def("first_signal"), &facts), 1);
        assert_eq!(progress(def("million_keys"), &facts), 0);
        facts.total_keys = 2_000_000;
        assert_eq!(progress(def("million_keys"), &facts), 1_000_000);
        facts.mouse_mm = 42_195_000;
        assert_eq!(progress(def("marathon_mouse"), &facts), 42_195);
        facts.total_clicks = 10_000;
        facts.shortcuts.push(("Ctrl+Z", 10_000));
        facts.days_together = 400;
        facts.longest_streak = 9;
        facts.used_hours[3] = true;
        facts.used_month_day.push((10, 24));
        let ids = unlocked(&facts);
        for expected in [
            "first_signal",
            "million_keys",
            "marathon_mouse",
            "ten_thousand_clicks",
            "undo_master",
            "old_friend",
            "night_owl",
            "early_bird",
            "seven_day_streak",
            "programmer_day",
        ] {
            assert!(ids.contains(&expected), "{expected}");
        }
        assert_eq!(ids.len(), ACHIEVEMENTS.len());
    }

    #[test]
    fn hour_windows_and_dates_are_exclusive_at_the_end() {
        let mut facts = AchievementFacts::default();
        facts.used_hours[0] = true;
        assert_eq!(progress(def("early_bird"), &facts), 1);
        assert_eq!(progress(def("night_owl"), &facts), 0);
        facts.used_hours[4] = true;
        assert_eq!(progress(def("night_owl"), &facts), 0);
        facts.used_month_day.push((10, 24));
        assert_eq!(progress(def("programmer_day"), &facts), 1);
    }
}
