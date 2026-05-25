# Multi-stage Rust build for Tudor
# Stage 1: Builder
FROM rust:1.85-slim AS builder

WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src/ src/
RUN cargo build --release

# Stage 2: Runtime
FROM debian:bookworm-slim

# Install runtime dependencies (ca-certificates for OIDC HTTPS)
RUN apt-get update && apt-get install -y ca-certificates && rm -rf /var/lib/apt/lists/*

# Copy binary from builder
COPY --from=builder /src/target/release/tudor /usr/local/bin/tudor

# Create non-root user for OpenShift restricted SCC
RUN useradd -m -u 1001 -s /sbin/nologin tudor

# Switch to non-root user
USER 1001

# Expose port
EXPOSE 8000

# Default environment
ENV TUDOR_PORT=8000

# Run the application
ENTRYPOINT ["/usr/local/bin/tudor"]
