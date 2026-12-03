//! Store Orders API: products, carts and orders for a small online store.

pub mod error;
pub mod models;
pub mod routes;
pub mod store;

use axum::Router;
use axum::routing::{get, post, put};
use sqlx::PgPool;

/// Embedded migrations, applied at startup and by `#[sqlx::test]`.
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Build the HTTP router. Tests pass their own pool for isolation.
pub fn app(pool: PgPool) -> Router {
    Router::new()
        .route("/health", get(routes::health))
        .route(
            "/products",
            post(routes::create_product).get(routes::list_products),
        )
        .route(
            "/products/{id}",
            get(routes::get_product).patch(routes::update_product),
        )
        .route("/carts", post(routes::create_cart))
        .route("/carts/{id}", get(routes::get_cart))
        .route(
            "/carts/{cart_id}/items/{product_id}",
            put(routes::set_cart_item).delete(routes::remove_cart_item),
        )
        .route("/carts/{id}/checkout", post(routes::checkout))
        .route("/orders", get(routes::list_orders))
        .route("/orders/{id}", get(routes::get_order))
        .with_state(pool)
}
