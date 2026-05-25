# Tudor

*The Tudor Bonnet App* — A W3C Linked Web Storage (LWS) 1.0 server built in Rust, deployed on OpenShift.

Tudor auto-provisions per-user storage pods when OIDC users authenticate via Keycloak (or IBM Verify). It creates Controlled Identifier Documents (CID) and container hierarchies transparently — users just log in and get storage.

## Stack

- **Runtime**: Rust (axum + tokio)
- **Graph store**: QLever (SPARQL 1.1) or Amazon Neptune — abstracted behind `SparqlClient` trait
- **Blob store**: MinIO (S3-compatible) — abstracted behind `BlobStore` trait
- **Auth**: Keycloak OIDC → OAuth 2.0 Token Exchange (RFC 8693) → scoped JWT
- **Deployment**: OpenShift (Tudor + QLever StatefulSet + MinIO)

## Development Commands

```bash
cargo build                    # Build
cargo test                     # Run tests
cargo clippy -- -D warnings    # Lint (zero warnings required)
cargo fmt --check              # Format check
cargo run                      # Start server (needs SPARQL_QUERY_URL, S3_ENDPOINT, etc.)
docker compose up              # Start local QLever + MinIO
```

## Architecture

```
src/
├── main.rs              # Entry point
├── config.rs            # Env-based configuration
├── app.rs               # axum Router, middleware stack
├── auth/                # OIDC validation, Token Exchange, CID, JWT, WAC
├── storage/             # LWS CRUD handlers (containers, resources, linksets)
├── sparql/              # SparqlClient trait + HTTP impl (QLever/Neptune)
├── blob/                # BlobStore trait + S3 impl (MinIO)
└── notify/              # SSE notifications
```

**Data flow**: HTTP request → auth middleware (extract/validate Bearer token) → WAC check → storage handler → SPARQL queries to QLever + binary I/O to MinIO → response with LWS headers.

**Named graphs**: `urn:lws:system` (CID documents, storage descriptions), `urn:lws:user:{keycloak-sub}` (per-user data).

## Key Specs

- [LWS 1.0 Core](https://www.w3.org/TR/lws10-core/) — Protocol, containers, resources, linksets
- [LWS OIDC Auth Suite](https://www.w3.org/TR/lws10-authn-openid/) — OIDC identity binding

## Environment Variables

| Variable | Required | Default | Purpose |
|---|---|---|---|
| `TUDOR_BASE_URL` | Yes | — | Public URL (e.g., `https://tudor.example.com`) |
| `TUDOR_PORT` | No | 8000 | Listen port |
| `SPARQL_QUERY_URL` | Yes | — | QLever/Neptune query endpoint |
| `SPARQL_UPDATE_URL` | Yes | — | QLever/Neptune update endpoint |
| `S3_ENDPOINT` | Yes | — | MinIO endpoint |
| `S3_BUCKET` | Yes | — | MinIO bucket name |
| `S3_ACCESS_KEY` | Yes | — | MinIO access key |
| `S3_SECRET_KEY` | Yes | — | MinIO secret key |
| `S3_REGION` | No | us-east-1 | S3 region |
| `LWS_OIDC_ISSUER` | Yes | — | Keycloak issuer URL |
| `LWS_JWT_PRIVATE_KEY` | Yes | — | ES256 PEM for signing access tokens |

## Conventions

- **Rust 2024 edition**
- **Error handling**: `thiserror` for error enums, `anyhow` only in `main.rs` and tests. No `unwrap()` in library code.
- **Logging**: `tracing` crate. No `println!`.
- **Linting**: `cargo clippy -- -D warnings` must pass with zero warnings.
- **Formatting**: `cargo fmt` enforced.
- **Dependencies**: Prefer established crates. New deps need architect approval.
- **Comments**: Only when the *why* is non-obvious. No comments explaining what code does.
- **Tests**: Unit tests alongside code (`#[cfg(test)] mod tests`). Integration tests in `tests/`.

## First Consumer

[Porter](../porter/) — multi-agent orchestration platform. Porter's `pod-sync.js` reads/writes at `{PORTER_LWS_BASE_URL}/{userId}/porter/config.{json,ttl}` and subscribes to SSE notifications. Set `PORTER_LWS_BASE_URL` to Tudor's base URL.

## Team

Tudor uses specialized agents for implementation. Each agent has a `SKILL.md` in `.claude/skills/{role}/` defining their responsibilities, standards, and handoff protocols.

**Start with `team-lead`** to understand the orchestration model and assign work.

| Agent | Invoke | Domain | When to Use |
|---|---|---|---|
| **Team Lead** | `/team-lead` | Orchestration | Breaking down work, assigning tasks, validating deliverables, resolving conflicts |
| **Architect** | `/architect` | System Design | Trait definitions, module boundaries, dependency decisions, API review |
| **Rust Dev** | `/rust-dev` | Core Implementation | axum server, SPARQL client, S3 client, config, error types, shared utilities |
| **Auth Dev** | `/auth-dev` | Auth & Identity | OIDC validation, Token Exchange, CID documents, JWT signing, WAC, provisioning |
| **Protocol Dev** | `/protocol-dev` | LWS Protocol | Container/resource CRUD, linksets, ETags, Link headers, content negotiation, SSE |
| **DevOps** | `/devops` | Infrastructure | Containerfile, OpenShift manifests, QLever/MinIO deployment, Docker Compose |
| **QA** | `/qa` | Testing | Test strategy, integration tests, spec conformance, Porter integration |

### Validation Chain

Every deliverable goes through the appropriate validators before acceptance (see team-lead SKILL.md for the full matrix). The short version:

- **Module boundaries / APIs** → Architect → QA
- **Auth flows / WAC** → Auth Dev → QA
- **Protocol handlers** → Protocol Dev → QA
- **Infrastructure** → DevOps → QA
- **Spec ambiguity** → Team Lead → User

## Part of Chapeaux

Tudor lives under `chapeaux/` alongside Porter, Geoff, and other projects. See `../porter/` for the first consumer's codebase and `../porter/src/ui/sync/pod-sync.js` for the client-side LWS integration.
