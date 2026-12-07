# syntax=docker/dockerfile:1
# floord container image, with the console and the docs site built in. Build from the repo root:
#   docker build -f deploy/floord.Dockerfile -t floord .

FROM oven/bun:1.4.5 AS console
WORKDIR /console
COPY console/package.json console/bun.lock ./
RUN bun install --frozen-lockfile
COPY console/ ./
RUN bun run build

# The docs site (Fumadocs, static): its pages are site/docs, next to the app.
FROM oven/bun:1.4.5 AS docs
WORKDIR /site/app
COPY site/app/package.json site/app/bun.lock ./
RUN bun install --frozen-lockfile
COPY site/ /site/
# The server installer the site serves at /install-server.sh (app/install-server.sh/route.ts).
COPY deploy/install-server.sh /deploy/install-server.sh
RUN bun run build

FROM rust:1.99-slim-trixie AS build
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p floord \
    && cp target/release/floord /floord

FROM gcr.io/distroless/cc-debian13:nonroot
COPY --from=build /floord /usr/local/bin/floord
COPY --from=console /console/dist /usr/share/floor/console
COPY --from=docs /site/app/out /usr/share/floor/docs
ENV FLOORD_LOG__FORMAT=json \
    FLOORD_SERVER__METRICS_LISTEN=0.0.0.0:9464 \
    FLOORD_SERVER__CONSOLE_DIR=/usr/share/floor/console \
    FLOORD_SERVER__DOCS_DIR=/usr/share/floor/docs
EXPOSE 8080 9464 80 443 8883
USER nonroot
ENTRYPOINT ["/usr/local/bin/floord"]
CMD ["serve"]
