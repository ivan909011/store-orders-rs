//! Database access. Every function that changes more than one row runs in a transaction.

use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::error::{AppError, AppResult, Shortage};
use crate::models::{CartLine, CartView, Order, OrderItem, Product, ProductChanges, ProductCreate};

// --- Products -------------------------------------------------------------------

pub async fn create_product(pool: &PgPool, input: ProductCreate) -> AppResult<Product> {
    let result = sqlx::query_as!(
        Product,
        r#"INSERT INTO products (id, sku, name, price_cents, stock)
           VALUES ($1, $2, $3, $4, $5)
           RETURNING id, sku, name, price_cents, stock, created_at, updated_at"#,
        Uuid::new_v4(),
        input.sku,
        input.name,
        input.price_cents,
        input.stock,
    )
    .fetch_one(pool)
    .await;

    match result {
        Err(sqlx::Error::Database(error)) if error.is_unique_violation() => {
            Err(AppError::DuplicateSku(input.sku))
        }
        other => Ok(other?),
    }
}

pub async fn get_product(pool: &PgPool, id: Uuid) -> AppResult<Product> {
    sqlx::query_as!(
        Product,
        r#"SELECT id, sku, name, price_cents, stock, created_at, updated_at
           FROM products WHERE id = $1"#,
        id
    )
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| product_not_found(id))
}

pub async fn list_products(
    pool: &PgPool,
    limit: i64,
    offset: i64,
) -> AppResult<(Vec<Product>, i64)> {
    let products = sqlx::query_as!(
        Product,
        r#"SELECT id, sku, name, price_cents, stock, created_at, updated_at
           FROM products ORDER BY seq LIMIT $1 OFFSET $2"#,
        limit,
        offset
    )
    .fetch_all(pool)
    .await?;
    let total = sqlx::query_scalar!(r#"SELECT count(*) AS "count!" FROM products"#)
        .fetch_one(pool)
        .await?;
    Ok((products, total))
}

/// A single `UPDATE`, so a concurrent request can never see half of the change.
pub async fn update_product(
    pool: &PgPool,
    id: Uuid,
    changes: ProductChanges,
) -> AppResult<Product> {
    sqlx::query_as!(
        Product,
        r#"UPDATE products
           SET name = COALESCE($2, name),
               price_cents = COALESCE($3, price_cents),
               stock = COALESCE($4, stock),
               updated_at = now()
           WHERE id = $1
           RETURNING id, sku, name, price_cents, stock, created_at, updated_at"#,
        id,
        changes.name,
        changes.price_cents,
        changes.stock,
    )
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| product_not_found(id))
}

// --- Carts ----------------------------------------------------------------------

pub async fn create_cart(pool: &PgPool) -> AppResult<CartView> {
    let id = Uuid::new_v4();
    sqlx::query!("INSERT INTO carts (id, status) VALUES ($1, 'open')", id)
        .execute(pool)
        .await?;
    let mut conn = pool.acquire().await?;
    load_cart(&mut conn, id).await
}

pub async fn get_cart(pool: &PgPool, id: Uuid) -> AppResult<CartView> {
    let mut conn = pool.acquire().await?;
    load_cart(&mut conn, id).await
}

/// Set (not add to) a product's quantity in an open cart.
///
/// Stock is not checked or reserved here; it is checked at checkout.
pub async fn set_cart_item(
    pool: &PgPool,
    cart_id: Uuid,
    product_id: Uuid,
    quantity: i32,
) -> AppResult<CartView> {
    let mut tx = pool.begin().await?;
    lock_open_cart(&mut tx, cart_id).await?;
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM products WHERE id = $1) AS "exists!""#,
        product_id
    )
    .fetch_one(&mut *tx)
    .await?;
    if !exists {
        return Err(product_not_found(product_id));
    }
    sqlx::query!(
        r#"INSERT INTO cart_items (cart_id, product_id, quantity) VALUES ($1, $2, $3)
           ON CONFLICT (cart_id, product_id) DO UPDATE SET quantity = EXCLUDED.quantity"#,
        cart_id,
        product_id,
        quantity
    )
    .execute(&mut *tx)
    .await?;
    touch_cart(&mut tx, cart_id).await?;
    let cart = load_cart(&mut tx, cart_id).await?;
    tx.commit().await?;
    Ok(cart)
}

pub async fn remove_cart_item(
    pool: &PgPool,
    cart_id: Uuid,
    product_id: Uuid,
) -> AppResult<CartView> {
    let mut tx = pool.begin().await?;
    lock_open_cart(&mut tx, cart_id).await?;
    let deleted = sqlx::query!(
        "DELETE FROM cart_items WHERE cart_id = $1 AND product_id = $2",
        cart_id,
        product_id
    )
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if deleted == 0 {
        return Err(AppError::NotFound(format!(
            "Product {product_id} is not in cart {cart_id}"
        )));
    }
    touch_cart(&mut tx, cart_id).await?;
    let cart = load_cart(&mut tx, cart_id).await?;
    tx.commit().await?;
    Ok(cart)
}

// --- Checkout -------------------------------------------------------------------

/// Turn an open cart into an order. All or nothing.
///
/// Concurrency: the cart row is locked first, then every product in the cart is
/// locked in a fixed order (by id), so two checkouts that share products always
/// take their locks in the same order and cannot deadlock. Stock is checked and
/// decremented while those locks are held, so the store never oversells.
pub async fn checkout(pool: &PgPool, cart_id: Uuid) -> AppResult<Order> {
    let mut tx = pool.begin().await?;
    lock_open_cart(&mut tx, cart_id).await?;

    let mut lines = sqlx::query!(
        r#"SELECT ci.product_id, ci.quantity, ci.seq,
                  p.sku, p.name, p.price_cents, p.stock
           FROM cart_items ci
           JOIN products p ON p.id = ci.product_id
           WHERE ci.cart_id = $1
           ORDER BY p.id
           FOR UPDATE OF p"#,
        cart_id
    )
    .fetch_all(&mut *tx)
    .await?;
    if lines.is_empty() {
        return Err(AppError::EmptyCart(cart_id));
    }
    // Locks were taken in id order; the order itself keeps the cart's line order.
    lines.sort_by_key(|line| line.seq);

    let shortages: Vec<Shortage> = lines
        .iter()
        .filter(|line| line.quantity > line.stock)
        .map(|line| Shortage {
            product_id: line.product_id,
            requested: line.quantity,
            available: line.stock,
        })
        .collect();
    if !shortages.is_empty() {
        // Dropping `tx` without committing rolls everything back.
        return Err(AppError::InsufficientStock(shortages));
    }

    let items: Vec<OrderItem> = lines
        .iter()
        .map(|line| OrderItem {
            product_id: line.product_id,
            sku: line.sku.clone(),
            name: line.name.clone(),
            unit_price_cents: line.price_cents,
            quantity: line.quantity,
            line_total_cents: line.price_cents * i64::from(line.quantity),
        })
        .collect();
    let total_cents = items.iter().map(|item| item.line_total_cents).sum::<i64>();

    for item in &items {
        sqlx::query!(
            "UPDATE products SET stock = stock - $2, updated_at = now() WHERE id = $1",
            item.product_id,
            item.quantity
        )
        .execute(&mut *tx)
        .await?;
    }

    let order_id = Uuid::new_v4();
    let created_at = sqlx::query_scalar!(
        r#"INSERT INTO orders (id, cart_id, status, total_cents)
           VALUES ($1, $2, 'placed', $3)
           RETURNING created_at"#,
        order_id,
        cart_id,
        total_cents
    )
    .fetch_one(&mut *tx)
    .await?;

    for (position, item) in (0_i32..).zip(&items) {
        sqlx::query!(
            r#"INSERT INTO order_items
                 (order_id, position, product_id, sku, name, unit_price_cents, quantity, line_total_cents)
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8)"#,
            order_id,
            position,
            item.product_id,
            item.sku,
            item.name,
            item.unit_price_cents,
            item.quantity,
            item.line_total_cents
        )
        .execute(&mut *tx)
        .await?;
    }

    sqlx::query!(
        "UPDATE carts SET status = 'checked_out', updated_at = now() WHERE id = $1",
        cart_id
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok(Order {
        id: order_id,
        cart_id,
        status: "placed".into(),
        items,
        total_cents,
        created_at,
    })
}

// --- Orders ---------------------------------------------------------------------

pub async fn get_order(pool: &PgPool, id: Uuid) -> AppResult<Order> {
    let mut conn = pool.acquire().await?;
    load_order(&mut conn, id).await
}

pub async fn list_orders(pool: &PgPool, limit: i64, offset: i64) -> AppResult<(Vec<Order>, i64)> {
    let mut conn = pool.acquire().await?;
    let ids = sqlx::query_scalar!(
        "SELECT id FROM orders ORDER BY seq LIMIT $1 OFFSET $2",
        limit,
        offset
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut orders = Vec::with_capacity(ids.len());
    for id in ids {
        orders.push(load_order(&mut conn, id).await?);
    }
    let total = sqlx::query_scalar!(r#"SELECT count(*) AS "count!" FROM orders"#)
        .fetch_one(&mut *conn)
        .await?;
    Ok((orders, total))
}

// --- Helpers --------------------------------------------------------------------

fn product_not_found(id: Uuid) -> AppError {
    AppError::NotFound(format!("Product {id} not found"))
}

/// Lock the cart row for the rest of the transaction and make sure it is open.
async fn lock_open_cart(conn: &mut PgConnection, cart_id: Uuid) -> AppResult<()> {
    let status = sqlx::query_scalar!("SELECT status FROM carts WHERE id = $1 FOR UPDATE", cart_id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Cart {cart_id} not found")))?;
    if status != "open" {
        return Err(AppError::CartNotOpen(cart_id));
    }
    Ok(())
}

async fn touch_cart(conn: &mut PgConnection, cart_id: Uuid) -> AppResult<()> {
    sqlx::query!("UPDATE carts SET updated_at = now() WHERE id = $1", cart_id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

async fn load_cart(conn: &mut PgConnection, id: Uuid) -> AppResult<CartView> {
    let cart = sqlx::query!(
        "SELECT id, status, created_at, updated_at FROM carts WHERE id = $1",
        id
    )
    .fetch_optional(&mut *conn)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("Cart {id} not found")))?;

    let lines = sqlx::query!(
        r#"SELECT ci.product_id, ci.quantity, p.sku, p.name, p.price_cents
           FROM cart_items ci
           JOIN products p ON p.id = ci.product_id
           WHERE ci.cart_id = $1
           ORDER BY ci.seq"#,
        id
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|row| CartLine {
        product_id: row.product_id,
        sku: row.sku,
        name: row.name,
        unit_price_cents: row.price_cents,
        quantity: row.quantity,
        line_total_cents: row.price_cents * i64::from(row.quantity),
    })
    .collect::<Vec<_>>();

    Ok(CartView {
        id: cart.id,
        status: cart.status,
        total_cents: lines.iter().map(|line| line.line_total_cents).sum(),
        lines,
        created_at: cart.created_at,
        updated_at: cart.updated_at,
    })
}

async fn load_order(conn: &mut PgConnection, id: Uuid) -> AppResult<Order> {
    let order = sqlx::query!(
        "SELECT id, cart_id, status, total_cents, created_at FROM orders WHERE id = $1",
        id
    )
    .fetch_optional(&mut *conn)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("Order {id} not found")))?;

    let items = sqlx::query_as!(
        OrderItem,
        r#"SELECT product_id, sku, name, unit_price_cents, quantity, line_total_cents
           FROM order_items WHERE order_id = $1 ORDER BY position"#,
        id
    )
    .fetch_all(&mut *conn)
    .await?;

    Ok(Order {
        id: order.id,
        cart_id: order.cart_id,
        status: order.status,
        items,
        total_cents: order.total_cents,
        created_at: order.created_at,
    })
}
