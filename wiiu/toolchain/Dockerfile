# Builds the rust-wiiu "cafe" Rust toolchain (powerpc-nintendo-cafe, std) in isolation.
# Nothing from the host is mounted. Build with: docker build -t gopher64-wiiu-toolchain wiiu/toolchain
#
# Local patches on top of the rust-wiiu fork:
#  - d927125 (panic=unwind) needs an unreleased PowerPC `unwinding` crate checkout at ../../unwinding.
#    gopher64 does not need unwinding, so the commit is reverted and the target stays panic=abort.
#  - library/backtrace points to a local-only commit (9fc4857); pin the published parent instead.
#  - `-crbits` stops LLVM from emitting `crnand` followed by a conditional return on CR5. Cemu 2.6
#    (recompiler and interpreter) hangs on that sequence, which broke Path::file_name/parent and so
#    std::fs::create_dir_all. Real hardware executes it fine; the flag costs nothing there.
FROM ubuntu:24.04

ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
        build-essential ca-certificates curl git python3 cmake ninja-build \
        pkg-config libssl-dev xz-utils \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /src
RUN git clone --filter=blob:none --branch powerpc-nintendo-cafe \
        https://github.com/rust-wiiu/rust.git rust-cafe

WORKDIR /src/rust-cafe
RUN git config user.email "build@example.invalid" && git config user.name "build" \
    && git revert --no-edit d927125404f \
    && git update-index --add --cacheinfo 160000,d902726a1dcdc1e1c66f73d1162181b5423c645b,library/backtrace \
    && sed -i 's/features: "+hard-float,+fpu,+longcall".into()/features: "+hard-float,+fpu,+longcall,-crbits".into()/' compiler/rustc_target/src/spec/targets/powerpc_nintendo_cafe.rs \
    && grep -q -- '-crbits' compiler/rustc_target/src/spec/targets/powerpc_nintendo_cafe.rs \
    && git commit -a -m "build: pin backtrace, disable crbits" -m "Local patches for the Docker toolchain image."

COPY bootstrap.toml bootstrap.toml
RUN sed -i "s/@HOST@/$(uname -m)-unknown-linux-gnu/" bootstrap.toml \
    && grep -q -- 'unknown-linux-gnu' bootstrap.toml \
    && python3 x.py build --stage 1 library
