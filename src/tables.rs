//! Table builders for everything outside the food diary.

use crate::model::{
    BodyValue, DietaryPreferences, Exercises, FastingSession, Feeling, Goals, Product, Settings,
    StreakDay, Subscription, User,
};
use crate::nutrient::{NutrientTableBuilder, NutrientVec};
use crate::table::{Cell, Table, TableBuilder};
use std::collections::HashMap;

/// Sorts a map's keys so a re-run over the same range produces the same file.
fn sorted<V>(map: &HashMap<String, V>) -> Vec<(&String, &V)> {
    let mut pairs: Vec<_> = map.iter().collect();
    pairs.sort_by_key(|(k, _)| *k);
    pairs
}

pub fn products(products: &HashMap<String, Product>) -> (Table, Table) {
    let mut meta = NutrientTableBuilder::new(
        "products",
        [
            "product_id",
            "name",
            "producer",
            "category",
            "base_unit",
            "is_verified",
            "is_private",
            "is_deleted",
            "has_ean",
            "eans",
            "language",
            "countries",
            "updated_at",
        ],
        &[],
    );
    let mut servings = TableBuilder::new("product_servings", ["product_id", "serving", "amount"]);

    for (id, product) in sorted(products) {
        meta.push(
            vec![
                Cell::Str(id.clone()),
                Cell::opt_str(product.name.clone()),
                Cell::opt_str(product.producer.clone()),
                Cell::opt_str(product.category.clone()),
                Cell::opt_str(product.base_unit.clone()),
                Cell::from(product.is_verified),
                Cell::from(product.is_private),
                Cell::from(product.is_deleted),
                Cell::from(product.has_ean),
                Cell::join(&product.eans, ";"),
                Cell::opt_str(product.language.clone()),
                Cell::join(&product.countries, ";"),
                Cell::opt_str(product.updated_at.clone()),
            ],
            // per one base unit, exactly as the API reports them
            NutrientVec::from_map(&product.nutrients, 1.0),
        );
        for serving in &product.servings {
            servings.push(vec![
                Cell::Str(id.clone()),
                Cell::opt_str(serving.serving.clone()),
                Cell::num(serving.amount),
            ]);
        }
    }
    (meta.finish(), servings.finish())
}

pub fn goals(dates: &[String], goals: &HashMap<String, (Goals, Goals)>) -> Table {
    let mut builder = TableBuilder::new(
        "daily_goals",
        [
            "date",
            "variant",
            "energy_kcal",
            "carbs_g",
            "protein_g",
            "fat_g",
            "water_ml",
            "steps",
            "weight_kg",
        ],
    );
    for date in dates {
        let Some((effective, unmodified)) = goals.get(date) else {
            continue;
        };
        for (variant, source) in [("effective", effective), ("unmodified", unmodified)] {
            if source.0.is_empty() {
                continue;
            }
            builder.push(vec![
                Cell::Str(date.clone()),
                Cell::Str(variant.to_owned()),
                Cell::opt_num(source.get("energy.energy")),
                Cell::opt_num(source.get("nutrient.carb")),
                Cell::opt_num(source.get("nutrient.protein")),
                Cell::opt_num(source.get("nutrient.fat")),
                Cell::opt_num(source.get("water")),
                Cell::opt_num(source.get("activity.step")),
                Cell::opt_num(source.get("bodyvalue.weight")),
            ]);
        }
    }
    builder.finish()
}

/// Per-day activity, preferring the range endpoint's figures and filling in
/// distance, duration and provenance from the per-day one.
pub fn activity(
    dates: &[String],
    summary: &HashMap<String, crate::model::ExerciseSummary>,
    exercises: &HashMap<String, Exercises>,
) -> (Table, Table) {
    let mut daily = TableBuilder::new(
        "daily_activity",
        [
            "date",
            "steps",
            "activity_energy_kcal",
            "distance_m",
            "duration_min",
            "source",
            "gateway",
        ],
    );
    let mut workouts = TableBuilder::new(
        "exercises",
        [
            "date",
            "kind",
            "exercise_id",
            "name",
            "note",
            "energy_kcal",
            "duration_min",
            "distance_m",
            "steps",
            "source",
            "gateway",
        ],
    );

    for date in dates {
        let range = summary.get(date);
        let activity = exercises.get(date).and_then(|e| e.activity.as_ref());
        if range.is_some() || activity.is_some() {
            daily.push(vec![
                Cell::Str(date.clone()),
                Cell::opt_num(range.map(|r| r.steps).or(activity.map(|a| a.steps))),
                Cell::opt_num(range.map(|r| r.energy).or(activity.map(|a| a.energy))),
                Cell::opt_num(activity.map(|a| a.distance)),
                Cell::opt_num(range.map(|r| r.duration).or(activity.map(|a| a.duration))),
                Cell::opt_str(activity.and_then(|a| a.source.clone())),
                Cell::opt_str(activity.and_then(|a| a.gateway.clone())),
            ]);
        }

        let Some(log) = exercises.get(date) else {
            continue;
        };
        let sessions = log
            .training
            .iter()
            .map(|t| ("training", t))
            .chain(log.custom_training.iter().map(|t| ("custom_training", t)));
        for (kind, session) in sessions {
            workouts.push(vec![
                Cell::Str(date.clone()),
                Cell::Str(kind.to_owned()),
                Cell::opt_str(session.id.clone()),
                Cell::opt_str(session.name.clone()),
                Cell::opt_str(session.note.clone()),
                Cell::num(session.energy),
                Cell::num(session.duration),
                Cell::num(session.distance),
                Cell::num(session.steps),
                Cell::opt_str(session.source.clone()),
                Cell::opt_str(session.gateway.clone()),
            ]);
        }
    }
    (daily.finish(), workouts.finish())
}

/// Weight gets its own table because it is the one body value most people
/// actually track; the rest share `body_values`.
pub fn weight(entries: &[BodyValue]) -> Table {
    let mut builder = TableBuilder::new("weight", ["date", "logged_at", "weight_kg"]);
    for entry in entries {
        builder.push(vec![
            Cell::Str(day_of(&entry.date)),
            Cell::Str(entry.date.clone()),
            Cell::num(entry.value),
        ]);
    }
    builder.finish()
}

pub fn body_values(by_kind: &[(&'static str, Vec<BodyValue>)]) -> Table {
    let mut builder = TableBuilder::new("body_values", ["date", "logged_at", "type", "value"]);
    for (kind, entries) in by_kind {
        for entry in entries {
            builder.push(vec![
                Cell::Str(day_of(&entry.date)),
                Cell::Str(entry.date.clone()),
                Cell::Str((*kind).to_owned()),
                Cell::num(entry.value),
            ]);
        }
    }
    builder.finish()
}

pub fn feelings(dates: &[String], feelings: &HashMap<String, Feeling>) -> Table {
    let mut builder = TableBuilder::new("feelings", ["date", "note", "tags"]);
    for date in dates {
        let Some(feeling) = feelings.get(date) else {
            continue;
        };
        if feeling.note.is_none() && feeling.tags.is_empty() {
            continue;
        }
        builder.push(vec![
            Cell::Str(date.clone()),
            Cell::opt_str(feeling.note.clone()),
            Cell::join(&feeling.tags, ";"),
        ]);
    }
    builder.finish()
}

/// The endpoint returns the whole account's calendar; trimming it to the
/// requested range keeps this table joinable with every other one.
pub fn streak(dates: &[String], days: &HashMap<String, StreakDay>) -> Table {
    let in_range: std::collections::BTreeSet<&str> = dates.iter().map(String::as_str).collect();
    let mut builder = TableBuilder::new("streak", ["date", "daytimes", "origin_of_recovery"]);
    for (date, day) in sorted(days) {
        if !in_range.contains(date.as_str()) {
            continue;
        }
        builder.push(vec![
            Cell::Str(date.clone()),
            Cell::join(&day.daytimes, ";"),
            Cell::opt_str(day.origin_of_recovery.clone()),
        ]);
    }
    builder.finish()
}

/// The profile is a single row. `redact` blanks the fields that identify the
/// account rather than describe it — worth reaching for before handing the
/// export to anything else.
pub fn profile(user: &User, redact: bool) -> Table {
    let mut builder = TableBuilder::new(
        "profile",
        [
            "uuid",
            "email",
            "first_name",
            "last_name",
            "sex",
            "date_of_birth",
            "body_height_cm",
            "start_weight_kg",
            "weight_change_per_week_kg",
            "goal",
            "pal",
            "city",
            "country",
            "language",
            "locale",
            "timezone_offset",
            "unit_mass",
            "unit_energy",
            "unit_length",
            "unit_serving",
            "unit_glucose",
            "diet_name",
            "diet_carb_percentage",
            "diet_fat_percentage",
            "diet_protein_percentage",
            "is_premium",
            "premium_type",
            "login_type",
            "email_confirmation_status",
            "newsletter_opt_in",
            "registration_date",
            "last_active_date",
            "reset_date",
            "tags",
        ],
    );
    let private = |value: Option<String>| {
        if redact {
            Cell::Null
        } else {
            Cell::opt_str(value)
        }
    };
    let diet = user.diet.as_ref();
    builder.push(vec![
        private(user.uuid.clone()),
        private(user.email.clone()),
        private(user.first_name.clone()),
        private(user.last_name.clone()),
        Cell::opt_str(user.sex.clone()),
        private(user.date_of_birth.clone()),
        Cell::opt_num(user.body_height),
        Cell::opt_num(user.start_weight),
        Cell::opt_num(user.weight_change_per_week),
        Cell::opt_str(user.goal.clone()),
        Cell::opt_num(user.pal),
        private(user.city.clone()),
        Cell::opt_str(user.country.clone()),
        Cell::opt_str(user.language.clone()),
        Cell::opt_str(user.locale.clone()),
        Cell::opt_num(user.timezone_offset),
        Cell::opt_str(user.unit_mass.clone()),
        Cell::opt_str(user.unit_energy.clone()),
        Cell::opt_str(user.unit_length.clone()),
        Cell::opt_str(user.unit_serving.clone()),
        Cell::opt_str(user.unit_glucose.clone()),
        Cell::opt_str(diet.and_then(|d| d.name.clone())),
        Cell::opt_num(diet.and_then(|d| d.carb_percentage)),
        Cell::opt_num(diet.and_then(|d| d.fat_percentage)),
        Cell::opt_num(diet.and_then(|d| d.protein_percentage)),
        Cell::from(user.is_premium),
        Cell::opt_str(user.premium_type.clone()),
        Cell::opt_str(user.login_type.clone()),
        Cell::opt_str(user.email_confirmation_status.clone()),
        Cell::from(user.newsletter_opt_in),
        Cell::Str(user.registration_date.clone()),
        Cell::opt_str(user.last_active_date.clone()),
        Cell::opt_str(user.reset_date.clone()),
        Cell::join(&user.tags, ";"),
    ]);
    builder.finish()
}

/// Settings are modelled as a map, so the table is long rather than wide: one
/// row per toggle. That way a setting YAZIO adds later still lands in the
/// export without a code change.
pub fn settings(settings: &Settings, preferences: &DietaryPreferences) -> Table {
    let mut builder = TableBuilder::new("settings", ["setting", "value"]);
    for (key, value) in &settings.0 {
        builder.push(vec![
            Cell::Str(key.replace('.', "_")),
            match value {
                serde_json::Value::Null => Cell::Null,
                serde_json::Value::Bool(b) => Cell::Bool(*b),
                serde_json::Value::Number(n) => n.as_f64().map_or(Cell::Null, Cell::num),
                serde_json::Value::String(s) => Cell::Str(s.clone()),
                other => Cell::Str(other.to_string()),
            },
        ]);
    }
    builder.push(vec![
        Cell::Str("dietary_restriction".to_owned()),
        Cell::opt_str(preferences.restriction.clone()),
    ]);
    builder.finish()
}

pub fn subscriptions(records: &[Subscription]) -> Table {
    let mut builder = TableBuilder::new(
        "subscriptions",
        [
            "start",
            "end",
            "type",
            "status",
            "gateway",
            "base_plan_id",
            "last_status_change_at",
        ],
    );
    for record in records {
        builder.push(vec![
            Cell::opt_str(record.start.clone()),
            Cell::opt_str(record.end.clone()),
            Cell::opt_str(record.kind.clone()),
            Cell::opt_str(record.status.clone()),
            Cell::opt_str(record.gateway.clone()),
            Cell::opt_str(record.base_plan_id.clone()),
            Cell::opt_str(record.last_status_change_at.clone()),
        ]);
    }
    builder.finish()
}

/// Fasting history nests two arrays per session, so it becomes three tables
/// joined on a synthetic `session` index — the API gives the sessions no id.
///
/// The three are not the same kind of thing, which the column names now say:
///
///  * `fasting_history` — one row per session, with real start and end stamps.
///  * `fasting_periods` — the session's repeating TEMPLATE. `start_day` and
///    `end_day` are offsets within the cycle (0, 1, 2 …), not dates, and
///    `slot` numbers the boundary within one cycle.
///  * `fasting_patches` — the actual fasts, with real timestamps. `occurrence`
///    counts repetitions of the template from the session start, so it ranges
///    far beyond the number of slots: a 7-slot template running for 87 days
///    produces occurrences up to 87.
///
/// `slot` and `occurrence` were both called `period` until it became clear
/// that 79% of patch rows on a real account carried a value out of range for
/// the template — the shared name invited a join that does not hold.
pub fn fasting(sessions: &[FastingSession]) -> (Table, Table, Table) {
    let mut history = TableBuilder::new("fasting_history", ["session", "key", "start", "end"]);
    let mut periods = TableBuilder::new(
        "fasting_periods",
        [
            "session",
            "slot",
            "start_day",
            "start_time",
            "end_day",
            "end_time",
        ],
    );
    let mut patches =
        TableBuilder::new("fasting_patches", ["session", "occurrence", "start", "end"]);

    for (index, session) in sessions.iter().enumerate() {
        let id = index + 1;
        history.push(vec![
            Cell::from(id),
            Cell::opt_str(session.key.clone()),
            Cell::opt_str(session.start.clone()),
            Cell::opt_str(session.end.clone()),
        ]);
        for (position, period) in session.fasting_periods.iter().enumerate() {
            periods.push(vec![
                Cell::from(id),
                Cell::from(position),
                Cell::from(period.start.day),
                Cell::opt_str(period.start.time.clone()),
                Cell::from(period.end.day),
                Cell::opt_str(period.end.time.clone()),
            ]);
        }
        for patch in &session.patches {
            patches.push(vec![
                Cell::from(id),
                Cell::from(patch.period_index),
                Cell::opt_str(patch.start.clone()),
                Cell::opt_str(patch.end.clone()),
            ]);
        }
    }
    (history.finish(), periods.finish(), patches.finish())
}

/// Body-value and weight timestamps are `YYYY-MM-DD HH:MM:SS`; the date half is
/// what joins them to everything else.
fn day_of(timestamp: &str) -> String {
    timestamp
        .split_whitespace()
        .next()
        .unwrap_or(timestamp)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weight_splits_the_timestamp_into_a_joinable_date() {
        let table = weight(&[BodyValue {
            date: "2026-08-02 20:14:37".into(),
            value: 81.5,
        }]);
        assert_eq!(table.rows[0][0], Cell::Str("2026-08-02".into()));
        assert_eq!(table.rows[0][1], Cell::Str("2026-08-02 20:14:37".into()));
        assert_eq!(table.rows[0][2], Cell::Num(81.5));
    }

    #[test]
    fn redacting_the_profile_blanks_identity_but_keeps_the_body_data() {
        let user = User {
            registration_date: "2022-09-19 10:00:00".into(),
            email: Some("someone@example.com".into()),
            uuid: Some("abc".into()),
            body_height: Some(180.0),
            sex: Some("male".into()),
            ..User::default()
        };
        let table = profile(&user, true);
        let at = |name: &str| table.columns.iter().position(|c| c == name).unwrap();
        assert_eq!(table.rows[0][at("email")], Cell::Null);
        assert_eq!(table.rows[0][at("uuid")], Cell::Null);
        assert_eq!(table.rows[0][at("body_height_cm")], Cell::Int(180));
        assert_eq!(table.rows[0][at("sex")], Cell::Str("male".into()));
    }
}
