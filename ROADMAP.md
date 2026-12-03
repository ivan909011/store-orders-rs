# Roadmap

Each item lists the questions that have to be answered while building it. They are open on purpose: there is more than one reasonable answer, and the choice should be written down with its trade-offs.

## 1. Stock reservation (~8 h)

Stock is only checked at checkout today.

- Reserve when an item is added to the cart, or when checkout starts?
- How long does a reservation last, and how does it expire: a background Tokio task, or lazily on the next read?
- Where do reservations live: a `reservations` table, or a `reserved` column on `products`?

## 2. Idempotent checkout (~5 h)

- `Idempotency-Key` header: required or optional? How long are keys kept?
- Same key with a different body: error or replay?
- Store the key in the same transaction as the order, so a crash can't leave one without the other.

## 3. Discount coupons (~8 h)

- Percentage and fixed coupons, minimum order value, expiry and usage limit.
- Usage limit under concurrency: `UPDATE coupons SET used = used + 1 WHERE used < max_uses`, or a row lock?
- R$ 10,00 off three equal items doesn't divide into whole cents: which line gets the extra cent? This decides refund amounts later.

## 4. Cancellation, partial returns and refunds (~8 h)

- Can a placed order be cancelled, and does stock go back?
- Refund for one returned item from an order with a coupon: line price minus that line's share of the discount?
- If a return drops the order below the coupon's minimum, is the coupon taken back?

## 5. Observability and limits (~5 h)

- Request IDs and structured logs with `tower-http` tracing.
- Request timeouts and body size limits.
- Measure p50/p95/p99 latency under a documented load (e.g. `oha` or k6) before optimising anything.

## 6. Keyset pagination (~3 h)

- Replace `limit/offset` with a cursor on `seq`, which stays stable while rows are inserted.

Only made-up sample data is used in development and tests.
