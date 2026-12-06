ARG DISTRO
FROM rust:1.100.0-trixie@sha256:e84068000361bf3d4a5ba2b7647f62893528b1eb9f847d7a23b493f5ce8ea254 AS rust
FROM ${DISTRO}
ARG PROFILE
COPY --from=rust /usr/local/rustup /usr/local/rustup
COPY --from=rust /usr/local/cargo/bin /usr/local/cargo/bin
ENV RUSTUP_HOME=/usr/local/rustup PATH=/usr/local/cargo/bin:$PATH
COPY dependencies.sh /tmp/dependencies.sh
RUN /tmp/dependencies.sh "$PROFILE"
WORKDIR /work
RUN if [ "$PROFILE" = debian-test ]; then rustup component add clippy rustfmt; fi
