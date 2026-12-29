# zack-server plus the zack CLI with the v1 importer. Migrations run at startup.
FROM rust:1.100.1-slim-trixie AS build
WORKDIR /src
COPY . .
RUN cargo build --locked --release \
      -p zack-server -p zack-cli --features zack-cli/migration

# The search model, 187 MB of pinned data. Without it the server searches by words.
FROM debian:trixie-slim AS model
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl
COPY scripts/search-model.sh /
RUN /search-model.sh /model

FROM debian:trixie-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=model /model ./model
COPY --from=build /src/target/release/zack-server /src/target/release/zack /usr/local/bin/
COPY migrations ./migrations
COPY licenses ./licenses
# Railway passes RAILWAY_GIT_COMMIT_SHA. Elsewhere use --build-arg ZACK_GIT_SHA=...
ARG ZACK_GIT_SHA
ARG RAILWAY_GIT_COMMIT_SHA
ENV ZACK_COMMIT=${ZACK_GIT_SHA:-$RAILWAY_GIT_COMMIT_SHA} \
    MIGRATIONS_DIR=/app/migrations
# The release workflow puts the list of licences here. The pattern lets a build without it pass.
COPY LICENSE THIRD_PARTY_LICENSES.tx[t] ./
# The release whose app /download offers, and the key it is signed with. Empty in a build by hand.
ARG ZACK_RELEASE_BASE_URL ZACK_RELEASE_PUBLIC_KEY
ENV ZACK_RELEASE_BASE_URL=$ZACK_RELEASE_BASE_URL ZACK_RELEASE_PUBLIC_KEY=$ZACK_RELEASE_PUBLIC_KEY
# This headless image has no user keyring.
ENV ZACK_CREDENTIAL_STORE=file
USER 65532:65532
EXPOSE 3000
# The start period covers startup migrations.
HEALTHCHECK --interval=10s --timeout=5s --start-period=60s --retries=3 \
  CMD curl -fsS "http://127.0.0.1:${PORT:-3000}/api/health" || exit 1
CMD ["zack-server"]
