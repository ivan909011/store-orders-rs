# store-orders-rs

[![CI](https://github.com/ivan909011/store-orders-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/ivan909011/store-orders-rs/actions/workflows/ci.yml)

A REST API for a small online store (products with stock, shopping carts and orders) written in Rust with **Axum**, **Tokio**, **Serde** and **SQLx** on **PostgreSQL**.

It has the same endpoints and business rules as my Python version, [store-orders-api](https://github.com/ivan909011/store-orders-api), so the two can be compared side by side. The Python version keeps data in memory behind a lock; this one stores everything in PostgreSQL and relies on transactions and row locks.

**Who it's for:** it's my personal backend project, and a reference for handling money, stock and concurrency correctly in an async Rust service.

**Built with:** Rust (edition 2024), Axum 0.8, Tokio, Serde, SQLx 0.8 with compile-time checked queries, PostgreSQL 16. Tooling: cargo test with `#[sqlx::test]`, clippy, rustfmt, GitHub Actions.

## Quick start

```bash
docker compose up -d                  # PostgreSQL on localhost:5432
cp .env.example .env
export $(grep -v '^#' .env | xargs)
cargo run                             # applies migrations, then listens on :8000
```

```bash
curl -s http://127.0.0.1:8000/health
```

## API

| Method | Path | Success | Errors |
| --- | --- | --- | --- |
| GET | `/health` | 200 | |
| POST | `/products` | 201 + `Location` | 409 duplicate SKU, 422 |
| GET | `/products?limit&offset` | 200 + `X-Total-Count` | 422 |
| GET | `/products/{id}` | 200 | 404 |
| PATCH | `/products/{id}` | 200 | 404, 422 |
| POST | `/carts` | 201 + `Location` | |
| GET | `/carts/{id}` | 200 | 404 |
| PUT | `/carts/{id}/items/{product_id}` | 200 | 404, 409 cart closed, 422 |
| DELETE | `/carts/{id}/items/{product_id}` | 200 | 404, 409 cart closed |
| POST | `/carts/{id}/checkout` | 201 + `Location` | 404, 409 empty / closed / not enough stock |
| GET | `/orders?limit&offset` | 200 + `X-Total-Count` | 422 |
| GET | `/orders/{id}` | 200 | 404 |

Errors have a stable `code` next to the human-readable `detail`:

```json
{
  "detail": "Not enough stock for 1 product(s)",
  "code": "insufficient_stock",
  "shortages": [{ "product_id": "3f2c...", "requested": 3, "available": 1 }]
}
```

## Design notes

- **Money is `i64` cents** in Rust and `BIGINT` in PostgreSQL. No floats anywhere.
- **Checkout is one transaction.** It locks the cart row, then locks every product in the cart with `SELECT ... FOR UPDATE`, checks stock, decrements it, writes the order and closes the cart. If any line lacks stock, nothing changes and every shortage is reported.
- **No deadlocks between checkouts.** Product rows are always locked in the same order (by id), so two carts that share products can't wait on each other.
- **The database is the last line of defence.** `CHECK (stock >= 0)` makes overselling impossible even if application code is wrong.
- **Orders are snapshots.** SKU, name and unit price are copied into `order_items`, so later product changes don't rewrite history.
- **`PATCH` tells "missing" from `null`.** Fields are `Option<Option<T>>`: an absent field is left alone, an explicit `null` is rejected with 422.
- **Strict input.** Unknown JSON fields are rejected (`deny_unknown_fields`), as are fractional or out-of-range numbers.
- **Database errors are logged, not leaked.** Clients get a generic 500 with `code: internal_error`.

## Development

```bash
docker compose up -d
export DATABASE_URL=postgres://postgres:postgres@localhost:5432/store
cargo test                               # each test gets its own fresh database
cargo clippy --all-targets -- -D warnings
cargo fmt
```

SQL queries are checked at compile time. The `.sqlx/` folder holds the query metadata so the project builds without a database (CI sets `SQLX_OFFLINE=true`). After changing a query, regenerate it with [sqlx-cli](https://github.com/launchbadge/sqlx/tree/main/sqlx-cli):

```bash
cargo install sqlx-cli --no-default-features --features rustls,postgres
cargo sqlx prepare -- --all-targets
```

## Project layout

```
migrations/        SQL schema (applied at startup and by the tests)
src/lib.rs         router
src/routes.rs      HTTP handlers
src/models.rs      request/response types and validation
src/store.rs       SQL queries and the checkout transaction
src/error.rs       error type and its HTTP mapping
tests/             integration tests, including concurrent checkouts
```

## Roadmap

Planned work and open design questions are in [ROADMAP.md](ROADMAP.md).

## License

Released under the [MIT License](LICENSE).
