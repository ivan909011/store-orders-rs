//! Test helpers: send requests to the router without opening a network port.

#![allow(dead_code)]

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

pub const MISSING_ID: &str = "00000000-0000-0000-0000-000000000000";

pub struct Response {
    pub status: StatusCode,
    pub headers: axum::http::HeaderMap,
    pub body: Value,
}

impl Response {
    pub fn header(&self, name: &str) -> &str {
        self.headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
    }
}

pub struct Api {
    router: Router,
    sku_counter: std::cell::Cell<u32>,
}

impl Api {
    pub fn new(pool: PgPool) -> Self {
        Self {
            router: store_orders_rs::app(pool),
            sku_counter: std::cell::Cell::new(0),
        }
    }

    pub async fn send(&self, method: Method, uri: &str, body: Option<Value>) -> Response {
        let builder = Request::builder().method(method).uri(uri);
        let request = match body {
            Some(json) => builder
                .header("content-type", "application/json")
                .body(Body::from(json.to_string())),
            None => builder.body(Body::empty()),
        }
        .unwrap();
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()))
        };
        Response {
            status,
            headers,
            body,
        }
    }

    pub async fn get(&self, uri: &str) -> Response {
        self.send(Method::GET, uri, None).await
    }

    pub async fn post(&self, uri: &str, body: Option<Value>) -> Response {
        self.send(Method::POST, uri, body).await
    }

    pub async fn put(&self, uri: &str, body: Value) -> Response {
        self.send(Method::PUT, uri, Some(body)).await
    }

    pub async fn patch(&self, uri: &str, body: Value) -> Response {
        self.send(Method::PATCH, uri, Some(body)).await
    }

    pub async fn delete(&self, uri: &str) -> Response {
        self.send(Method::DELETE, uri, None).await
    }

    /// Create a product; `overrides` replaces any of the default fields.
    pub async fn create_product(&self, overrides: Value) -> Value {
        let n = self.sku_counter.get() + 1;
        self.sku_counter.set(n);
        let mut body = json!({ "sku": format!("SKU-{n}"), "name": "Product", "price_cents": 1000, "stock": 10 });
        for (key, value) in overrides.as_object().cloned().unwrap_or_default() {
            body[key] = value;
        }
        let response = self.post("/products", Some(body)).await;
        assert_eq!(response.status, StatusCode::CREATED, "{}", response.body);
        response.body
    }

    /// Create an open cart filled with `(product_id, quantity)` pairs.
    pub async fn create_cart(&self, items: &[(&str, i32)]) -> Value {
        let mut cart = self.post("/carts", None).await.body;
        for (product_id, quantity) in items {
            let response = self
                .put(
                    &format!("/carts/{}/items/{product_id}", id(&cart)),
                    json!({ "quantity": quantity }),
                )
                .await;
            assert_eq!(response.status, StatusCode::OK, "{}", response.body);
            cart = response.body;
        }
        cart
    }
}

pub fn id(value: &Value) -> &str {
    value["id"].as_str().expect("object has an id")
}
