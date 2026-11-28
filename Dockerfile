# One image, three roles chosen at run time (ADR 027): api, worker, migrate. Set AP_ROLE (or pass the role as the first
# argument). Built once per commit by .github/workflows/deploy.yml and promoted by digest, never rebuilt.
# Base images are pinned by digest (bump: docs/deploy.md, "Bumping base images").
FROM rust:1.100.0-bookworm@sha256:75d26c23c24cc6ea1cdabf0714a6bff8fd7bf3248716043fd7ae86dac7f41b94 AS build
WORKDIR /src
COPY . .
# No `testkit` feature: the test API never ships (ADR 023).
# The built-in packs are embedded in the binary (crates/manifest/build.rs); external ones come from AP_PACKS_PATH.
RUN cargo build --release --locked -p server --bin server

FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --no-create-home app
COPY --from=build /src/target/release/server /usr/local/bin/server
COPY deploy/entrypoint.sh /usr/local/bin/entrypoint.sh
USER 10001
ENV LISTEN=0.0.0.0:8080
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/entrypoint.sh"]
