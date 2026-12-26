# The release server as a container, for a host that does HTTPS in front. `docs/server.md` says which variables it needs.
#   docker build -f tools/server/Dockerfile .
FROM rust:1.100.1-slim-trixie AS build
WORKDIR /drip
COPY . .
RUN cargo build --release --locked -p drip-server

FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl openssl && rm -rf /var/lib/apt/lists/* && useradd --create-home drip
COPY --from=build /drip/target/release/drip-server /usr/local/bin/
COPY --chmod=755 tools/server/begin /usr/local/bin/begin
USER drip
CMD ["begin"]
