//! HTTP handlers. They validate input, call the store, and shape the response.

use axum::Json;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::header::LOCATION;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::error::AppResult;
use crate::models::{
    CartItemSet, CartView, Order, PageParams, Product, ProductCreate, ProductUpdate,
};
use crate::store;

pub const TOTAL_COUNT_HEADER: &str = "x-total-count";

type JsonBody<T> = Result<Json<T>, JsonRejection>;
type PageQuery = Result<Query<PageParams>, QueryRejection>;
type Created<T> = (StatusCode, HeaderMap, Json<T>);
type Listed<T> = (HeaderMap, Json<Vec<T>>);

pub async fn health() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

// --- Products -------------------------------------------------------------------

pub async fn create_product(
    State(pool): State<PgPool>,
    body: JsonBody<ProductCreate>,
) -> AppResult<Created<Product>> {
    let Json(input) = body?;
    let product = store::create_product(&pool, input.validate()?).await?;
    Ok(created(format!("/products/{}", product.id), product))
}

pub async fn list_products(
    State(pool): State<PgPool>,
    query: PageQuery,
) -> AppResult<Listed<Product>> {
    let (limit, offset) = query?.validate()?;
    let (products, total) = store::list_products(&pool, limit, offset).await?;
    Ok(listed(products, total))
}

pub async fn get_product(
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
) -> AppResult<Json<Product>> {
    Ok(Json(store::get_product(&pool, id).await?))
}

pub async fn update_product(
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    body: JsonBody<ProductUpdate>,
) -> AppResult<Json<Product>> {
    let Json(input) = body?;
    Ok(Json(
        store::update_product(&pool, id, input.validate()?).await?,
    ))
}

// --- Carts ----------------------------------------------------------------------

pub async fn create_cart(State(pool): State<PgPool>) -> AppResult<Created<CartView>> {
    let cart = store::create_cart(&pool).await?;
    Ok(created(format!("/carts/{}", cart.id), cart))
}

pub async fn get_cart(
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
) -> AppResult<Json<CartView>> {
    Ok(Json(store::get_cart(&pool, id).await?))
}

pub async fn set_cart_item(
    State(pool): State<PgPool>,
    Path((cart_id, product_id)): Path<(Uuid, Uuid)>,
    body: JsonBody<CartItemSet>,
) -> AppResult<Json<CartView>> {
    let Json(input) = body?;
    let input = input.validate()?;
    Ok(Json(
        store::set_cart_item(&pool, cart_id, product_id, input.quantity).await?,
    ))
}

pub async fn remove_cart_item(
    State(pool): State<PgPool>,
    Path((cart_id, product_id)): Path<(Uuid, Uuid)>,
) -> AppResult<Json<CartView>> {
    Ok(Json(
        store::remove_cart_item(&pool, cart_id, product_id).await?,
    ))
}

pub async fn checkout(
    State(pool): State<PgPool>,
    Path(cart_id): Path<Uuid>,
) -> AppResult<Created<Order>> {
    let order = store::checkout(&pool, cart_id).await?;
    Ok(created(format!("/orders/{}", order.id), order))
}

// --- Orders ---------------------------------------------------------------------

pub async fn list_orders(State(pool): State<PgPool>, query: PageQuery) -> AppResult<Listed<Order>> {
    let (limit, offset) = query?.validate()?;
    let (orders, total) = store::list_orders(&pool, limit, offset).await?;
    Ok(listed(orders, total))
}

pub async fn get_order(State(pool): State<PgPool>, Path(id): Path<Uuid>) -> AppResult<Json<Order>> {
    Ok(Json(store::get_order(&pool, id).await?))
}

// --- Helpers --------------------------------------------------------------------

fn created<T>(location: String, body: T) -> Created<T> {
    let mut headers = HeaderMap::new();
    if let Ok(value) = HeaderValue::from_str(&location) {
        headers.insert(LOCATION, value);
    }
    (StatusCode::CREATED, headers, Json(body))
}

fn listed<T>(items: Vec<T>, total: i64) -> Listed<T> {
    let mut headers = HeaderMap::new();
    headers.insert(TOTAL_COUNT_HEADER, HeaderValue::from(total));
    (headers, Json(items))
}
