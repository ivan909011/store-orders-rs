//! Application errors and how they map to HTTP responses.
//!
//! Every error body has a human-readable `detail` and a stable, machine-readable `code`.

use axum::Json;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::json;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Shortage {
    pub product_id: Uuid,
    pub requested: i32,
    pub available: i32,
}

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{0}")]
    Validation(String),
    #[error("{0}")]
    NotFound(String),
    #[error("A product with SKU {0:?} already exists")]
    DuplicateSku(String),
    #[error("Cart {0} has already been checked out")]
    CartNotOpen(Uuid),
    #[error("Cart {0} has no items")]
    EmptyCart(Uuid),
    #[error("Not enough stock for {} product(s)", .0.len())]
    InsufficientStock(Vec<Shortage>),
    #[error("database error")]
    Database(#[from] sqlx::Error),
}

impl AppError {
    fn status(&self) -> StatusCode {
        match self {
            Self::Validation(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::DuplicateSku(_)
            | Self::CartNotOpen(_)
            | Self::EmptyCart(_)
            | Self::InsufficientStock(_) => StatusCode::CONFLICT,
            Self::Database(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    fn code(&self) -> &'static str {
        match self {
            Self::Validation(_) => "validation_error",
            Self::NotFound(_) => "not_found",
            Self::DuplicateSku(_) => "duplicate_sku",
            Self::CartNotOpen(_) => "cart_not_open",
            Self::EmptyCart(_) => "empty_cart",
            Self::InsufficientStock(_) => "insufficient_stock",
            Self::Database(_) => "internal_error",
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        if let Self::Database(error) = &self {
            // Log the real cause, but never leak database details to the client.
            tracing::error!(%error, "database error");
        }
        let mut body = json!({ "detail": self.to_string(), "code": self.code() });
        if let Self::InsufficientStock(shortages) = &self {
            body["shortages"] = json!(shortages);
        }
        (self.status(), Json(body)).into_response()
    }
}

impl From<JsonRejection> for AppError {
    fn from(rejection: JsonRejection) -> Self {
        Self::Validation(rejection.body_text())
    }
}

impl From<QueryRejection> for AppError {
    fn from(rejection: QueryRejection) -> Self {
        Self::Validation(rejection.body_text())
    }
}

pub type AppResult<T> = Result<T, AppError>;
