# Builds and signs Windows drivers on Linux. See system/driver/build.sh.
FROM debian:trixie
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends ca-certificates git cmake \
    ninja-build gcc-mingw-w64-x86-64-win32 g++-mingw-w64-x86-64-win32 clang openssl osslsigncode python3
