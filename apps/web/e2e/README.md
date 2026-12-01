# End-to-end tests

Playwright drives the built web client served by a real `lumen-server` with a
fresh PostgreSQL database; the tests serve their own feed on port 18099.

```bash
# 1. A throwaway database
docker run -d --rm --name lumen-e2e-db -e POSTGRES_USER=lumen -e POSTGRES_PASSWORD=lumen \
  -e POSTGRES_DB=lumen -p 55433:5432 pgvector/pgvector:pg17

# 2. The web client and the server serving it
pnpm build
(cd ../server && cargo build -p lumen-server)
DATABASE_URL=postgres://lumen:lumen@localhost:55433/lumen LUMEN_LISTEN=127.0.0.1:18080 \
  LUMEN_WEB_DIR=$PWD/dist ../server/target/debug/lumen-server &

# 3. The tests
pnpm exec playwright install chromium webkit
pnpm e2e
```

The tests expect an empty database (the first one creates the admin).
The `webkit` project runs the specs for what showed only in WebKit (the
desktop app); `pnpm e2e --project desktop` leaves it out.
`scripts/check.sh e2e` runs the same steps (there is no hosted CI).
