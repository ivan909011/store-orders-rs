//! Request and response types, plus input validation.
//!
//! Money is always an integer number of cents (`i64`). Floats are never used for prices.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use uuid::Uuid;

use crate::error::{AppError, AppResult};

pub const NAME_MAX_LENGTH: usize = 120;
pub const SKU_MAX_LENGTH: usize = 40;
pub const MAX_PRICE_CENTS: i64 = 100_000_000; // R$ 1.000.000,00
pub const MAX_STOCK: i32 = 1_000_000;
pub const MAX_ITEM_QUANTITY: i32 = 100;
pub const DEFAULT_PAGE_SIZE: i64 = 20;
pub const MAX_PAGE_SIZE: i64 = 100;

// --- Products -------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProductCreate {
    pub sku: String,
    pub name: String,
    pub price_cents: i64,
    #[serde(default)]
    pub stock: i32,
}

impl ProductCreate {
    pub fn validate(mut self) -> AppResult<Self> {
        validate_sku(&self.sku)?;
        self.name = validate_name(&self.name)?;
        validate_price(self.price_cents)?;
        validate_stock(self.stock)?;
        Ok(self)
    }
}

/// Partial update. A field may be omitted, but not set to `null`.
///
/// `Option<Option<T>>` tells the two cases apart: `None` means the field was
/// absent, `Some(None)` means it was sent as `null`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProductUpdate {
    #[serde(default, deserialize_with = "present")]
    pub name: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    pub price_cents: Option<Option<i64>>,
    #[serde(default, deserialize_with = "present")]
    pub stock: Option<Option<i32>>,
}

/// Validated changes for a product. `None` means "leave as is".
#[derive(Debug, Default)]
pub struct ProductChanges {
    pub name: Option<String>,
    pub price_cents: Option<i64>,
    pub stock: Option<i32>,
}

impl ProductUpdate {
    pub fn validate(self) -> AppResult<ProductChanges> {
        let nulls: Vec<&str> = [
            ("name", matches!(self.name, Some(None))),
            ("price_cents", matches!(self.price_cents, Some(None))),
            ("stock", matches!(self.stock, Some(None))),
        ]
        .into_iter()
        .filter_map(|(field, is_null)| is_null.then_some(field))
        .collect();
        if !nulls.is_empty() {
            return Err(AppError::Validation(format!(
                "Fields cannot be null: {}",
                nulls.join(", ")
            )));
        }

        let changes = ProductChanges {
            name: self
                .name
                .flatten()
                .map(|name| validate_name(&name))
                .transpose()?,
            price_cents: self.price_cents.flatten(),
            stock: self.stock.flatten(),
        };
        if changes.name.is_none() && changes.price_cents.is_none() && changes.stock.is_none() {
            return Err(AppError::Validation(
                "At least one field must be provided".into(),
            ));
        }
        if let Some(price) = changes.price_cents {
            validate_price(price)?;
        }
        if let Some(stock) = changes.stock {
            validate_stock(stock)?;
        }
        Ok(changes)
    }
}

fn present<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Product {
    pub id: Uuid,
    pub sku: String,
    pub name: String,
    pub price_cents: i64,
    pub stock: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

// --- Carts ----------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CartItemSet {
    pub quantity: i32,
}

impl CartItemSet {
    pub fn validate(self) -> AppResult<Self> {
        if !(1..=MAX_ITEM_QUANTITY).contains(&self.quantity) {
            return Err(AppError::Validation(format!(
                "quantity must be between 1 and {MAX_ITEM_QUANTITY}"
            )));
        }
        Ok(self)
    }
}

/// A cart line priced at the product's *current* price.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CartLine {
    pub product_id: Uuid,
    pub sku: String,
    pub name: String,
    pub unit_price_cents: i64,
    pub quantity: i32,
    pub line_total_cents: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CartView {
    pub id: Uuid,
    pub status: String,
    pub lines: Vec<CartLine>,
    pub total_cents: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

// --- Orders ---------------------------------------------------------------------

/// A snapshot of the product at checkout time; later price changes don't affect it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderItem {
    pub product_id: Uuid,
    pub sku: String,
    pub name: String,
    pub unit_price_cents: i64,
    pub quantity: i32,
    pub line_total_cents: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    pub id: Uuid,
    pub cart_id: Uuid,
    pub status: String,
    pub items: Vec<OrderItem>,
    pub total_cents: i64,
    pub created_at: DateTime<Utc>,
}

// --- Pagination -----------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct PageParams {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

impl PageParams {
    /// Returns `(limit, offset)` after checking the bounds.
    pub fn validate(&self) -> AppResult<(i64, i64)> {
        let limit = self.limit.unwrap_or(DEFAULT_PAGE_SIZE);
        let offset = self.offset.unwrap_or(0);
        if !(1..=MAX_PAGE_SIZE).contains(&limit) {
            return Err(AppError::Validation(format!(
                "limit must be between 1 and {MAX_PAGE_SIZE}"
            )));
        }
        if offset < 0 {
            return Err(AppError::Validation("offset must not be negative".into()));
        }
        Ok((limit, offset))
    }
}

// --- Field rules ----------------------------------------------------------------

/// Uppercase letters, digits and dashes, starting with a letter or digit.
fn validate_sku(sku: &str) -> AppResult<()> {
    let valid_chars = sku
        .chars()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-');
    let valid =
        !sku.is_empty() && sku.len() <= SKU_MAX_LENGTH && valid_chars && !sku.starts_with('-');
    if valid {
        Ok(())
    } else {
        Err(AppError::Validation(format!(
            "sku must be 1-{SKU_MAX_LENGTH} uppercase letters, digits or dashes, not starting with a dash"
        )))
    }
}

fn validate_name(name: &str) -> AppResult<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > NAME_MAX_LENGTH {
        return Err(AppError::Validation(format!(
            "name must be 1-{NAME_MAX_LENGTH} characters after trimming"
        )));
    }
    Ok(name.to_owned())
}

fn validate_price(price_cents: i64) -> AppResult<()> {
    if (0..=MAX_PRICE_CENTS).contains(&price_cents) {
        Ok(())
    } else {
        Err(AppError::Validation(format!(
            "price_cents must be between 0 and {MAX_PRICE_CENTS}"
        )))
    }
}

fn validate_stock(stock: i32) -> AppResult<()> {
    if (0..=MAX_STOCK).contains(&stock) {
        Ok(())
    } else {
        Err(AppError::Validation(format!(
            "stock must be between 0 and {MAX_STOCK}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sku_rules() {
        assert!(validate_sku("TSHIRT-M").is_ok());
        assert!(validate_sku("A1").is_ok());
        for bad in ["", "tshirt", "-A", "A B", &"A".repeat(SKU_MAX_LENGTH + 1)] {
            assert!(validate_sku(bad).is_err(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn name_is_trimmed_and_bounded() {
        assert_eq!(validate_name("  Mug  ").unwrap(), "Mug");
        assert!(validate_name("   ").is_err());
        assert!(validate_name(&"é".repeat(NAME_MAX_LENGTH)).is_ok());
        assert!(validate_name(&"é".repeat(NAME_MAX_LENGTH + 1)).is_err());
    }

    #[test]
    fn update_tells_null_from_missing() {
        let null: ProductUpdate = serde_json::from_str(r#"{"stock": null}"#).unwrap();
        assert!(null.validate().is_err());

        let empty: ProductUpdate = serde_json::from_str("{}").unwrap();
        assert!(empty.validate().is_err());

        let ok: ProductUpdate = serde_json::from_str(r#"{"stock": 3}"#).unwrap();
        let changes = ok.validate().unwrap();
        assert_eq!(changes.stock, Some(3));
        assert_eq!(changes.price_cents, None);
    }

    #[test]
    fn page_bounds() {
        let params = |limit, offset| PageParams { limit, offset };
        assert_eq!(
            params(None, None).validate().unwrap(),
            (DEFAULT_PAGE_SIZE, 0)
        );
        assert!(params(Some(0), None).validate().is_err());
        assert!(params(Some(MAX_PAGE_SIZE + 1), None).validate().is_err());
        assert!(params(None, Some(-1)).validate().is_err());
    }
}
