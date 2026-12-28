# Builds the installer for Windows, and edits the boot settings of the stick. See apps/installer/build.sh.
FROM rust:1-slim-trixie
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends gcc-mingw-w64-x86-64-win32 libhivex-bin libwin-hivex-perl \
    && rustup target add x86_64-pc-windows-gnu && rustup component add clippy
