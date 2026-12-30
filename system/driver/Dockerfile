# Builds and signs Windows drivers on Linux. See system/driver/build.sh.
# This image is Debian trixie with Rust 1.101.0.
FROM rust:1.101.0-slim-trixie@sha256:80ef3a39857119e38e07dec5b547e64e0834a0454a94786fd3b4addf82d18f97
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends ca-certificates git cmake \
    ninja-build gcc-mingw-w64-x86-64-win32 g++-mingw-w64-x86-64-win32 clang openssl osslsigncode python3
RUN rustup target add x86_64-pc-windows-gnu && cargo install --quiet --locked --version 0.29.4 --root /usr/local cbindgen
