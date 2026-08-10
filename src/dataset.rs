//! Which slices of the account to export.
//!
//! Everything is on by default. The knob exists mostly to cut request count:
//! the per-day endpoints (`goals`, `feelings`) each cost one request per logged
//! day, which dominates a multi-year export.

use clap::ValueEnum;
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, ValueEnum)]
pub enum Dataset {
    /// Diary entries, per-meal and per-day totals.
    Diary,
    /// Product details behind each diary entry. One request per distinct food.
    Products,
    /// Recipe details, ingredients and instructions.
    Recipes,
    /// Steps, distance, active energy and logged workouts.
    Activity,
    Water,
    /// Daily calorie, macro, step and water targets. One request per day.
    Goals,
    /// Weight history.
    Weight,
    /// Body fat, waist, hip, chest and muscle ratio.
    BodyValues,
    /// The daily note and mood tags. One request per day.
    Feelings,
    /// The logging streak calendar.
    Streak,
    /// Profile, settings and subscriptions.
    Account,
    Fasting,
}

use Dataset::*;

pub const ALL: [Dataset; 12] = [
    Diary, Products, Recipes, Activity, Water, Goals, Weight, BodyValues, Feelings, Streak,
    Account, Fasting,
];

impl Dataset {
    /// Datasets this one is meaningless without.
    fn requires(self) -> &'static [Dataset] {
        match self {
            Products | Recipes => &[Diary],
            _ => &[],
        }
    }
}

/// `include` replaces the default set when non-empty; `exclude` then subtracts;
/// finally dependencies are pulled back in.
///
/// Returns the resolved set alongside any dataset that a dependency re-added
/// after the user excluded it, so the caller can say so rather than silently
/// overriding them.
pub fn resolve(include: &[Dataset], exclude: &[Dataset]) -> (BTreeSet<Dataset>, Vec<Dataset>) {
    let mut selected: BTreeSet<Dataset> = if include.is_empty() {
        ALL.into_iter().collect()
    } else {
        include.iter().copied().collect()
    };
    for dataset in exclude {
        selected.remove(dataset);
    }

    let mut forced = Vec::new();
    loop {
        let missing: Vec<Dataset> = selected
            .iter()
            .flat_map(|d| d.requires())
            .copied()
            .filter(|d| !selected.contains(d))
            .collect();
        if missing.is_empty() {
            break;
        }
        for dataset in missing {
            if exclude.contains(&dataset) {
                forced.push(dataset);
            }
            selected.insert(dataset);
        }
    }
    forced.sort();
    forced.dedup();
    (selected, forced)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_on_by_default() {
        let (selected, forced) = resolve(&[], &[]);
        assert_eq!(selected.len(), ALL.len());
        assert!(forced.is_empty());
    }

    #[test]
    fn include_replaces_the_default_set() {
        let (selected, _) = resolve(&[Weight], &[]);
        assert_eq!(selected, [Weight].into_iter().collect());
    }

    #[test]
    fn exclude_subtracts_from_the_default_set() {
        let (selected, _) = resolve(&[], &[Feelings, Goals]);
        assert!(!selected.contains(&Feelings));
        assert!(!selected.contains(&Goals));
        assert!(selected.contains(&Diary));
    }

    #[test]
    fn dependencies_are_pulled_back_in_and_reported() {
        // products are meaningless without the diary entries that reference them
        let (selected, forced) = resolve(&[Products], &[]);
        assert!(selected.contains(&Diary));
        assert!(forced.is_empty());

        let (selected, forced) = resolve(&[], &[Diary]);
        assert!(selected.contains(&Diary), "re-added by Products/Recipes");
        assert_eq!(forced, [Diary]);
    }
}
