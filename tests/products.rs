mod common;

use axum::http::StatusCode;
use common::{Api, MISSING_ID, id};
use serde_json::{Value, json};
use sqlx::PgPool;

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn health(pool: PgPool) {
    let api = Api::new(pool);
    assert_eq!(api.get("/health").await.body, json!({ "status": "ok" }));
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn create_returns_product_and_location(pool: PgPool) {
    let api = Api::new(pool);

    let response = api
        .post(
            "/products",
            Some(json!({ "sku": "MUG-01", "name": "  Coffee mug  ", "price_cents": 2990, "stock": 5 })),
        )
        .await;

    assert_eq!(response.status, StatusCode::CREATED);
    let product = &response.body;
    assert_eq!(product["name"], "Coffee mug");
    assert_eq!(product["price_cents"], 2990);
    assert_eq!(product["stock"], 5);
    assert_eq!(
        response.header("location"),
        format!("/products/{}", id(product))
    );
    assert_eq!(
        api.get(&format!("/products/{}", id(product))).await.body,
        *product
    );
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn stock_defaults_to_zero(pool: PgPool) {
    let api = Api::new(pool);
    let response = api
        .post(
            "/products",
            Some(json!({ "sku": "A", "name": "a", "price_cents": 1 })),
        )
        .await;
    assert_eq!(response.body["stock"], 0);
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn duplicate_sku_is_a_conflict(pool: PgPool) {
    let api = Api::new(pool);
    api.create_product(json!({ "sku": "MUG-01" })).await;

    let response = api
        .post(
            "/products",
            Some(json!({ "sku": "MUG-01", "name": "Other", "price_cents": 1 })),
        )
        .await;

    assert_eq!(response.status, StatusCode::CONFLICT);
    assert_eq!(response.body["code"], "duplicate_sku");
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn rejects_invalid_create_bodies(pool: PgPool) {
    let api = Api::new(pool);
    let cases: [(&str, Value); 7] = [
        ("lowercase sku", json!({ "sku": "mug-01" })),
        ("sku starts with dash", json!({ "sku": "-MUG" })),
        ("blank name", json!({ "name": "   " })),
        ("negative price", json!({ "price_cents": -1 })),
        ("fractional price", json!({ "price_cents": 9.99 })),
        ("negative stock", json!({ "stock": -1 })),
        ("unknown field", json!({ "color": "red" })),
    ];
    for (case, changes) in cases {
        let mut body = json!({ "sku": "MUG-01", "name": "Mug", "price_cents": 100, "stock": 1 });
        for (key, value) in changes.as_object().unwrap() {
            body[key] = value.clone();
        }
        let response = api.post("/products", Some(body)).await;
        assert_eq!(
            response.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "case: {case}"
        );
        assert_eq!(response.body["code"], "validation_error", "case: {case}");
    }
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn missing_product_is_404(pool: PgPool) {
    let api = Api::new(pool);
    let response = api.get(&format!("/products/{MISSING_ID}")).await;
    assert_eq!(response.status, StatusCode::NOT_FOUND);
    assert_eq!(response.body["code"], "not_found");
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn list_paginates_in_creation_order(pool: PgPool) {
    let api = Api::new(pool);
    let mut ids = Vec::new();
    for _ in 0..3 {
        ids.push(id(&api.create_product(json!({})).await).to_owned());
    }

    let response = api.get("/products?limit=2&offset=1").await;

    let listed: Vec<&str> = response.body.as_array().unwrap().iter().map(id).collect();
    assert_eq!(listed, ids[1..3]);
    assert_eq!(response.header("x-total-count"), "3");
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn rejects_invalid_pagination(pool: PgPool) {
    let api = Api::new(pool);
    for query in ["limit=0", "limit=101", "offset=-1", "limit=abc"] {
        let response = api.get(&format!("/products?{query}")).await;
        assert_eq!(
            response.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "query: {query}"
        );
    }
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn update_changes_only_given_fields(pool: PgPool) {
    let api = Api::new(pool);
    let product = api
        .create_product(json!({ "name": "Mug", "price_cents": 1000, "stock": 3 }))
        .await;

    let response = api
        .patch(
            &format!("/products/{}", id(&product)),
            json!({ "price_cents": 1200 }),
        )
        .await;

    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(response.body["price_cents"], 1200);
    assert_eq!(response.body["name"], "Mug");
    assert_eq!(response.body["stock"], 3);
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn update_rejects_invalid_bodies(pool: PgPool) {
    let api = Api::new(pool);
    let product = api.create_product(json!({})).await;
    let cases = [
        ("no fields", json!({})),
        ("null", json!({ "price_cents": null })),
        ("negative stock", json!({ "stock": -5 })),
        ("sku is immutable", json!({ "sku": "NEW" })),
    ];
    for (case, body) in cases {
        let response = api
            .patch(&format!("/products/{}", id(&product)), body)
            .await;
        assert_eq!(
            response.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "case: {case}"
        );
    }
    let unchanged = api.get(&format!("/products/{}", id(&product))).await.body;
    assert_eq!(unchanged, product);
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn update_missing_product_is_404(pool: PgPool) {
    let api = Api::new(pool);
    let response = api
        .patch(&format!("/products/{MISSING_ID}"), json!({ "stock": 1 }))
        .await;
    assert_eq!(response.status, StatusCode::NOT_FOUND);
}
