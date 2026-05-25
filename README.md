# Tudor

Tudor is a W3C Linked Web Storage (LWS) 1.0 server built in Rust with axum and tokio. It auto-provisions per-user storage pods when OIDC users authenticate via Keycloak or IBM Verify, creating Controlled Identifier Documents (CID) and container hierarchies transparently. Compliant with the [LWS 1.0 Core](https://www.w3.org/TR/lws10-core/) protocol and [LWS OIDC Auth Suite](https://www.w3.org/TR/lws10-authn-openid/) specification.

## Features

- LWS 1.0 Core protocol implementation (containers, resources, linksets)
- OIDC authentication with auto-provisioning of user storage
- CID v1.0 (Controlled Identifier Documents)
- Token Exchange via OAuth 2.0 Token Exchange (RFC 8693)
- WAC (Web Access Control) with container inheritance
- SPARQL 1.1 graph store backend (QLever or Amazon Neptune)
- S3-compatible blob storage (MinIO)
- SSE (Server-Sent Events) notifications for real-time updates
- OpenShift deployment manifests

## Quick Start

Start local QLever and MinIO instances:

```bash
docker compose up -d
```

Generate an ES256 private key for JWT signing:

```bash
openssl ecparam -genkey -name prime256v1 -noout -out jwt-private-key.pem
```

Set required environment variables:

```bash
export TUDOR_BASE_URL=http://localhost:8000
export SPARQL_QUERY_URL=http://localhost:7001
export SPARQL_UPDATE_URL=http://localhost:7001
export S3_ENDPOINT=http://localhost:9000
export S3_BUCKET=tudor
export S3_ACCESS_KEY=minioadmin
export S3_SECRET_KEY=minioadmin
export LWS_OIDC_ISSUER=https://keycloak.example.com/realms/myrealm
export LWS_JWT_PRIVATE_KEY="$(cat jwt-private-key.pem)"
```

Run the server:

```bash
cargo run
```

Check the health endpoint:

```bash
curl http://localhost:8000/health
```

## Configuration

All configuration is via environment variables:

| Variable | Required | Default | Purpose |
|---|---|---|---|
| `TUDOR_BASE_URL` | Yes | — | Public URL (e.g., `https://tudor.example.com`) |
| `TUDOR_PORT` | No | 8000 | Listen port |
| `SPARQL_QUERY_URL` | Yes | — | QLever/Neptune query endpoint |
| `SPARQL_UPDATE_URL` | Yes | — | QLever/Neptune update endpoint |
| `SPARQL_ACCESS_TOKEN` | No | — | Bearer token for SPARQL endpoint (if required) |
| `S3_ENDPOINT` | Yes | — | MinIO/S3 endpoint URL |
| `S3_BUCKET` | Yes | — | S3 bucket name |
| `S3_ACCESS_KEY` | Yes | — | S3 access key |
| `S3_SECRET_KEY` | Yes | — | S3 secret key |
| `S3_REGION` | No | us-east-1 | S3 region |
| `LWS_OIDC_ISSUER` | Yes | — | Keycloak/OIDC issuer URL |
| `LWS_JWT_PRIVATE_KEY` | Yes | — | ES256 private key PEM for signing access tokens |

## Building from Source

Requires Rust 1.85+ with Rust 2024 edition support:

```bash
cargo build --release
```

The binary will be at `target/release/tudor`.

## Docker

Build the Docker image:

```bash
docker build -t tudor .
```

Run the container with environment variables:

```bash
docker run -p 8000:8000 \
  -e TUDOR_BASE_URL=http://localhost:8000 \
  -e SPARQL_QUERY_URL=http://qlever:7001 \
  -e SPARQL_UPDATE_URL=http://qlever:7001 \
  -e S3_ENDPOINT=http://minio:9000 \
  -e S3_BUCKET=tudor \
  -e S3_ACCESS_KEY=minioadmin \
  -e S3_SECRET_KEY=minioadmin \
  -e LWS_OIDC_ISSUER=https://keycloak.example.com/realms/myrealm \
  -e LWS_JWT_PRIVATE_KEY="$(cat jwt-private-key.pem)" \
  tudor
```

## Deployment

OpenShift deployment manifests are in `deploy/openshift/`. The deployment includes:

- Tudor Deployment with configurable replicas
- QLever StatefulSet with persistent storage
- MinIO Deployment with S3-compatible blob storage
- Services and Routes for external access
- Secrets for sensitive configuration

Apply the manifests:

```bash
oc apply -f deploy/openshift/
```

## Architecture

```
src/
├── main.rs              Entry point and server initialization
├── config.rs            Environment-based configuration
├── app.rs               Axum router and middleware stack
├── lib.rs               Public library interface
├── auth/                OIDC validation, Token Exchange, CID, JWT, and middleware
├── authz/               Web Access Control (WAC) authorization logic
├── storage/             LWS protocol handlers (containers, resources, linksets)
├── sparql/              SparqlClient trait and HTTP implementation for QLever/Neptune
├── blob/                BlobStore trait and S3 implementation for MinIO
└── notify/              Server-Sent Events (SSE) notification handlers
```

Data flow: HTTP request → auth middleware (extract/validate Bearer token) → WAC authorization check → storage handler → SPARQL queries to QLever + binary I/O to MinIO → response with LWS headers.

Named graphs: `urn:lws:system` (CID documents, storage descriptions), `urn:lws:user:{keycloak-sub}` (per-user data).

## Specifications

- [LWS 1.0 Core](https://www.w3.org/TR/lws10-core/) - Linked Web Storage protocol, containers, resources, and linksets
- [LWS OIDC Auth Suite](https://www.w3.org/TR/lws10-authn-openid/) - OIDC identity binding for LWS
- [RFC 8693: OAuth 2.0 Token Exchange](https://www.rfc-editor.org/rfc/rfc8693.html) - Token exchange protocol
- [RFC 9264: Linkset](https://www.rfc-editor.org/rfc/rfc9264.html) - Link relation type for linksets

## Contributing

Contributions welcome. Please open an issue to discuss before submitting a PR.

Code must pass linting and formatting checks:

```bash
cargo clippy -- -D warnings
cargo fmt --check
```

Run tests before submitting:

```bash
cargo test
```

## License

MIT - See [LICENSE](LICENSE) file for details.
