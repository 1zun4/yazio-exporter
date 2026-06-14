use serde::Deserialize;
use std::collections::HashMap;

#[derive(Deserialize)]
pub struct Token {
    pub access_token: String,
}

#[derive(Deserialize)]
pub struct User {
    pub registration_date: String,
}

#[derive(Deserialize, Clone)]
pub struct DailyNutrients {
    pub date: String,
    #[serde(default)]
    pub energy: f64,
    #[serde(default)]
    pub carb: f64,
    #[serde(default)]
    pub protein: f64,
    #[serde(default)]
    pub fat: f64,
    #[serde(default)]
    pub energy_goal: f64,
}

#[derive(Deserialize, Default)]
pub struct ConsumedItems {
    #[serde(default)]
    pub products: Vec<ConsumedProduct>,
    #[serde(default)]
    pub recipe_portions: Vec<RecipePortion>,
    #[serde(default)]
    pub simple_products: Vec<SimpleProduct>,
}

#[derive(Deserialize)]
pub struct ConsumedProduct {
    pub product_id: String,
    pub date: String,
    pub daytime: String,
    pub amount: f64,
    pub serving: Option<String>,
    pub serving_quantity: Option<f64>,
}

#[derive(Deserialize)]
pub struct RecipePortion {
    pub recipe_id: String,
    pub date: String,
    pub daytime: String,
    #[serde(default)]
    pub portion_count: f64,
}

#[derive(Deserialize)]
pub struct SimpleProduct {
    pub date: String,
    pub daytime: String,
    pub name: Option<String>,
    #[serde(default)]
    pub nutrients: Nutrients,
}

#[derive(Deserialize)]
pub struct Product {
    pub name: Option<String>,
    pub producer: Option<String>,
    // per base unit (gram or millilitre); multiply by `amount` for the total
    #[serde(default)]
    pub nutrients: Nutrients,
}

#[derive(Deserialize, Default)]
pub struct Exercises {
    pub activity: Option<Activity>,
}

#[derive(Deserialize, Clone, Copy)]
pub struct Activity {
    #[serde(default)]
    pub energy: f64,
    #[serde(default)]
    pub steps: f64,
}

#[derive(Deserialize)]
pub struct Water {
    #[serde(default)]
    pub water_intake: f64,
}

#[derive(Deserialize, Default, Clone)]
pub struct Nutrients(HashMap<String, f64>);

impl Nutrients {
    fn get(&self, key: &str) -> f64 {
        self.0.get(key).copied().unwrap_or(0.0)
    }
    pub fn energy(&self) -> f64 {
        self.get("energy.energy")
    }
    pub fn carbs(&self) -> f64 {
        self.get("nutrient.carb")
    }
    pub fn protein(&self) -> f64 {
        self.get("nutrient.protein")
    }
    pub fn fat(&self) -> f64 {
        self.get("nutrient.fat")
    }
}
