# The tools of the code checks, each at one exact version. See tools/check/README.md.
# This image is Debian trixie with Rust 1.101.0.
FROM rust:1.101.0-slim-trixie@sha256:80ef3a39857119e38e07dec5b547e64e0834a0454a94786fd3b4addf82d18f97 AS rust

FROM rust AS downloads
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends unzip xz-utils
WORKDIR /in
ADD --checksum=sha256:28827970d4166f58329182a0593f506ea54b40e34f18414ff43392baff9dc754 \
    https://github.com/koalaman/shellcheck/releases/download/v0.12.0/shellcheck-v0.12.0.linux.x86_64.tar.xz shellcheck.tar.xz
ADD --checksum=sha256:f2492d84c0608cccadabf7b1f94f0b669352f17c5d19ecac5f1418b6835f5e41 \
    https://github.com/mvdan/sh/releases/download/v3.15.0/shfmt_v3.15.0_linux_amd64 shfmt
ADD --checksum=sha256:d45e3e09868fe7feda84a8d3ea507529c651b5a251e4a39b628a4030180b02e1 \
    https://github.com/ast-grep/ast-grep/releases/download/0.51.4/app-x86_64-unknown-linux-gnu.zip ast-grep.zip
ADD --checksum=sha256:3ba60fd25d4aef361fbce189d57f1f08cf072ea99e4643fb4e53f06c3f01e28a \
    https://github.com/kucherenko/jscpd/releases/download/v5.5.0/jscpd-linux-x64-gnu.tar.gz jscpd.tar.gz
# clang-format 23.1.8, with LLVM's script for changed lines.
ADD --checksum=sha256:c19d177badee30701cdfc7d943102a806bf8455bd5061efda2082f68752ef843 \
    https://files.pythonhosted.org/packages/1f/59/7b2f54f5ea4a46f6b89d9d514070202b5b75a7f7ca4c3da29376c1545bc3/clang_format-23.1.8-py2.py3-none-manylinux_2_27_x86_64.manylinux_2_28_x86_64.whl clang-format.zip
# 7.6 is PowerShell's long-term branch.
ADD --checksum=sha256:8c0150127a24e1d2058b725d205fde9c64217934f9ff7bb1b5e14ccc68a2d798 \
    https://github.com/PowerShell/PowerShell/releases/download/v7.6.11/powershell-7.6.11-linux-x64.tar.gz powershell.tar.gz
ADD --checksum=sha256:14e634c828eb98efb9f40b2918ba90f139ed5eccdf663a2a747736d996995d60 \
    https://github.com/PowerShell/PSScriptAnalyzer/releases/download/1.25.0/PSScriptAnalyzer.1.25.0.nupkg analyzer.zip
RUN mkdir -p /opt/bin /opt/powershell/Modules/PSScriptAnalyzer \
    && tar -xJf shellcheck.tar.xz -C /opt/bin --strip-components=1 shellcheck-v0.12.0/shellcheck \
    && tar -xzf jscpd.tar.gz -C /opt/bin jscpd \
    && unzip -q ast-grep.zip ast-grep -d /opt/bin \
    && unzip -q clang-format.zip 'clang_format/*' -d /opt \
    && tar -xzf powershell.tar.gz -C /opt/powershell \
    && unzip -q analyzer.zip -x 'compatibility_profiles/*' -d /opt/powershell/Modules/PSScriptAnalyzer \
    && mv shfmt /opt/bin/ \
    && ln -s ../clang_format/data/bin/clang-format ../powershell/pwsh /opt/bin/ \
    && chmod -R a+rX /opt && chmod a+x /opt/bin/*

FROM rust
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends python3 \
    && rustup component add rustfmt clippy && rustup target add x86_64-pc-windows-gnu
COPY --from=downloads /opt /opt
ENV PATH=/opt/bin:$PATH DOTNET_SYSTEM_GLOBALIZATION_INVARIANT=1 POWERSHELL_TELEMETRY_OPTOUT=1 POWERSHELL_UPDATECHECK=Off
