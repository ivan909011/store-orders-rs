mod common;

use axum::http::StatusCode;
use common::{Api, MISSING_ID, id};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn new_cart_is_open_and_empty(pool: PgPool) {
    let api = Api::new(pool);

    let response = api.post("/carts", None).await;

    assert_eq!(response.status, StatusCode::CREATED);
    let cart = &response.body;
    assert_eq!(cart["status"], "open");
    assert_eq!(cart["lines"], json!([]));
    assert_eq!(cart["total_cents"], 0);
    assert_eq!(response.header("location"), format!("/carts/{}", id(cart)));
    assert_eq!(api.get(&format!("/carts/{}", id(cart))).await.body, *cart);
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn set_item_sets_quantity_instead_of_adding(pool: PgPool) {
    let api = Api::new(pool);
    let product = api.create_product(json!({ "price_cents": 250 })).await;
    let cart = api.create_cart(&[(id(&product), 2)]).await;

    let response = api
        .put(
            &format!("/carts/{}/items/{}", id(&cart), id(&product)),
            json!({ "quantity": 3 }),
        )
        .await;

    assert_eq!(response.body["lines"][0]["quantity"], 3);
    assert_eq!(response.body["lines"][0]["line_total_cents"], 750);
    assert_eq!(response.body["total_cents"], 750);
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn cart_shows_the_current_price(pool: PgPool) {
    let api = Api::new(pool);
    let product = api.create_product(json!({ "price_cents": 1000 })).await;
    let cart = api.create_cart(&[(id(&product), 2)]).await;

    api.patch(
        &format!("/products/{}", id(&product)),
        json!({ "price_cents": 1500 }),
    )
    .await;

    assert_eq!(
        api.get(&format!("/carts/{}", id(&cart))).await.body["total_cents"],
        3000
    );
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn remove_item_keeps_the_others_in_order(pool: PgPool) {
    let api = Api::new(pool);
    let first = api.create_product(json!({})).await;
    let drop = api.create_product(json!({})).await;
    let last = api.create_product(json!({})).await;
    let cart = api
        .create_cart(&[(id(&first), 1), (id(&drop), 1), (id(&last), 1)])
        .await;

    let response = api
        .delete(&format!("/carts/{}/items/{}", id(&cart), id(&drop)))
        .await;

    let lines: Vec<&str> = response.body["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line["product_id"].as_str().unwrap())
        .collect();
    assert_eq!(lines, [id(&first), id(&last)]);
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn remove_item_not_in_cart_is_404(pool: PgPool) {
    let api = Api::new(pool);
    let product = api.create_product(json!({})).await;
    let cart = api.create_cart(&[]).await;

    let response = api
        .delete(&format!("/carts/{}/items/{}", id(&cart), id(&product)))
        .await;

    assert_eq!(response.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn adding_to_cart_does_not_check_stock(pool: PgPool) {
    // Stock is only checked at checkout. See ROADMAP: reservation is an open decision.
    let api = Api::new(pool);
    let product = api.create_product(json!({ "stock": 1 })).await;
    let cart = api.create_cart(&[]).await;

    let response = api
        .put(
            &format!("/carts/{}/items/{}", id(&cart), id(&product)),
            json!({ "quantity": 5 }),
        )
        .await;

    assert_eq!(response.status, StatusCode::OK);
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn rejects_invalid_quantity(pool: PgPool) {
    let api = Api::new(pool);
    let product = api.create_product(json!({})).await;
    let cart = api.create_cart(&[]).await;
    for quantity in [json!(0), json!(-1), json!(101), json!(1.5), json!(null)] {
        let response = api
            .put(
                &format!("/carts/{}/items/{}", id(&cart), id(&product)),
                json!({ "quantity": quantity }),
            )
            .await;
        assert_eq!(
            response.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "quantity: {quantity}"
        );
    }
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn unknown_cart_or_product_is_404(pool: PgPool) {
    let api = Api::new(pool);
    let product = api.create_product(json!({})).await;
    let cart = api.create_cart(&[]).await;
    let quantity = json!({ "quantity": 1 });

    assert_eq!(
        api.get(&format!("/carts/{MISSING_ID}")).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        api.put(
            &format!("/carts/{MISSING_ID}/items/{}", id(&product)),
            quantity.clone()
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        api.put(
            &format!("/carts/{}/items/{MISSING_ID}", id(&cart)),
            quantity
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn checkout_creates_order_and_decrements_stock(pool: PgPool) {
    let api = Api::new(pool);
    let mug = api
        .create_product(json!({ "price_cents": 2990, "stock": 5 }))
        .await;
    let tee = api
        .create_product(json!({ "price_cents": 4990, "stock": 2 }))
        .await;
    let cart = api.create_cart(&[(id(&mug), 2), (id(&tee), 1)]).await;

    let response = api
        .post(&format!("/carts/{}/checkout", id(&cart)), None)
        .await;

    assert_eq!(response.status, StatusCode::CREATED);
    let order = &response.body;
    assert_eq!(order["status"], "placed");
    assert_eq!(order["total_cents"], 2 * 2990 + 4990);
    assert_eq!(order["items"][0]["product_id"], mug["id"]);
    assert_eq!(order["items"][1]["product_id"], tee["id"]);
    assert_eq!(
        response.header("location"),
        format!("/orders/{}", id(order))
    );
    assert_eq!(
        api.get(&format!("/products/{}", id(&mug))).await.body["stock"],
        3
    );
    assert_eq!(
        api.get(&format!("/products/{}", id(&tee))).await.body["stock"],
        1
    );
    assert_eq!(
        api.get(&format!("/carts/{}", id(&cart))).await.body["status"],
        "checked_out"
    );
    assert_eq!(
        api.get(&format!("/orders/{}", id(order))).await.body,
        *order
    );
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn order_keeps_the_price_at_checkout(pool: PgPool) {
    let api = Api::new(pool);
    let product = api.create_product(json!({ "price_cents": 1000 })).await;
    let cart = api.create_cart(&[(id(&product), 1)]).await;
    let order = api
        .post(&format!("/carts/{}/checkout", id(&cart)), None)
        .await
        .body;

    api.patch(
        &format!("/products/{}", id(&product)),
        json!({ "price_cents": 9999 }),
    )
    .await;

    assert_eq!(
        api.get(&format!("/orders/{}", id(&order))).await.body["total_cents"],
        1000
    );
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn insufficient_stock_fails_without_partial_changes(pool: PgPool) {
    let api = Api::new(pool);
    let plenty = api.create_product(json!({ "stock": 10 })).await;
    let scarce = api.create_product(json!({ "stock": 1 })).await;
    let cart = api.create_cart(&[(id(&plenty), 2), (id(&scarce), 3)]).await;

    let response = api
        .post(&format!("/carts/{}/checkout", id(&cart)), None)
        .await;

    assert_eq!(response.status, StatusCode::CONFLICT);
    assert_eq!(response.body["code"], "insufficient_stock");
    assert_eq!(
        response.body["shortages"],
        json!([{ "product_id": scarce["id"], "requested": 3, "available": 1 }])
    );
    // All or nothing: the product that had enough stock was not touched either.
    assert_eq!(
        api.get(&format!("/products/{}", id(&plenty))).await.body["stock"],
        10
    );
    assert_eq!(
        api.get(&format!("/carts/{}", id(&cart))).await.body["status"],
        "open"
    );
    assert_eq!(api.get("/orders").await.body, json!([]));
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn empty_cart_cannot_be_checked_out(pool: PgPool) {
    let api = Api::new(pool);
    let cart = api.create_cart(&[]).await;

    let response = api
        .post(&format!("/carts/{}/checkout", id(&cart)), None)
        .await;

    assert_eq!(response.status, StatusCode::CONFLICT);
    assert_eq!(response.body["code"], "empty_cart");
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn checked_out_cart_is_frozen(pool: PgPool) {
    let api = Api::new(pool);
    let product = api.create_product(json!({ "stock": 10 })).await;
    let cart = api.create_cart(&[(id(&product), 1)]).await;
    api.post(&format!("/carts/{}/checkout", id(&cart)), None)
        .await;

    let responses = [
        api.post(&format!("/carts/{}/checkout", id(&cart)), None)
            .await,
        api.put(
            &format!("/carts/{}/items/{}", id(&cart), id(&product)),
            json!({ "quantity": 2 }),
        )
        .await,
        api.delete(&format!("/carts/{}/items/{}", id(&cart), id(&product)))
            .await,
    ];

    for response in &responses {
        assert_eq!(response.status, StatusCode::CONFLICT);
        assert_eq!(response.body["code"], "cart_not_open");
    }
    assert_eq!(
        api.get(&format!("/products/{}", id(&product))).await.body["stock"],
        9
    );
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn checkout_missing_cart_is_404(pool: PgPool) {
    let api = Api::new(pool);
    let response = api
        .post(&format!("/carts/{MISSING_ID}/checkout"), None)
        .await;
    assert_eq!(response.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn list_orders_and_missing_order(pool: PgPool) {
    let api = Api::new(pool);
    let product = api.create_product(json!({})).await;
    let mut ids = Vec::new();
    for _ in 0..2 {
        let cart = api.create_cart(&[(id(&product), 1)]).await;
        let order = api
            .post(&format!("/carts/{}/checkout", id(&cart)), None)
            .await
            .body;
        ids.push(id(&order).to_owned());
    }

    let response = api.get("/orders?limit=1&offset=1").await;

    let listed: Vec<&str> = response.body.as_array().unwrap().iter().map(id).collect();
    assert_eq!(listed, ids[1..]);
    assert_eq!(response.header("x-total-count"), "2");
    assert_eq!(
        api.get(&format!("/orders/{MISSING_ID}")).await.status,
        StatusCode::NOT_FOUND
    );
}

/// Many buyers race for 5 units. Exactly 5 orders must succeed and stock must end at 0.
#[sqlx::test(migrator = "store_orders_rs::MIGRATOR")]
async fn concurrent_checkouts_never_oversell(pool: PgPool) {
    let api = Api::new(pool.clone());
    let product = api.create_product(json!({ "stock": 5 })).await;
    let product_id: Uuid = id(&product).parse().unwrap();

    let mut carts = Vec::new();
    for _ in 0..30 {
        let cart = api.create_cart(&[(id(&product), 1)]).await;
        carts.push(id(&cart).parse::<Uuid>().unwrap());
    }

    let tasks: Vec<_> = carts
        .into_iter()
        .map(|cart_id| {
            let pool = pool.clone();
            tokio::spawn(async move { store_orders_rs::store::checkout(&pool, cart_id).await })
        })
        .collect();
    let mut placed = 0;
    for task in tasks {
        match task.await.unwrap() {
            Ok(_) => placed += 1,
            Err(store_orders_rs::error::AppError::InsufficientStock(_)) => {}
            Err(other) => panic!("unexpected error: {other:?}"),
        }
    }

    assert_eq!(placed, 5);
    let stock = sqlx::query_scalar!("SELECT stock FROM products WHERE id = $1", product_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stock, 0);
}
