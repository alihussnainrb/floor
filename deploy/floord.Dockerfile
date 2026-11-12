# syntax=docker/dockerfile:1
# floord container image, with the console built in. Build from the repo root:
#   docker build -f deploy/floord.Dockerfile -t floord .

FROM oven/bun:1.3.14 AS console
WORKDIR /console
COPY console/package.json console/bun.lock ./
RUN bun install --frozen-lockfile
COPY console/ ./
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
ENV FLOORD_LOG__FORMAT=json \
    FLOORD_SERVER__METRICS_LISTEN=0.0.0.0:9464 \
    FLOORD_SERVER__CONSOLE_DIR=/usr/share/floor/console
EXPOSE 8080 9464 80 443 8883
USER nonroot
ENTRYPOINT ["/usr/local/bin/floord"]
CMD ["serve"]
