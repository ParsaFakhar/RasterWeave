#!/usr/bin/env bash
set -u
export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "${BASH_SOURCE[0]}")" || exit 1

if ! command -v cargo >/dev/null 2>&1; then
  SUDO=""; [ "$(id -u)" -ne 0 ] && SUDO="sudo"
  # apt-get update must come first or installs fail
  $SUDO apt-get update -qq >/dev/null 2>&1
  $SUDO apt-get install -y -qq --no-install-recommends curl ca-certificates build-essential pkg-config >/dev/null 2>&1
  # installer goes to /tmp, never into the workspace
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs -o /tmp/rustup-init.sh \
    || { echo "RUSTUP DOWNLOAD FAILED"; exit 1; }
  sh /tmp/rustup-init.sh -y --default-toolchain stable --profile minimal >/tmp/rustup.log 2>&1 \
    || { tail -5 /tmp/rustup.log; echo "RUSTUP INSTALL FAILED"; exit 1; }
fi

# rustup's own output is noisy; confirm success only through these two commands
cargo --version && rustc --version || { echo "RUST MISSING"; exit 1; }

if [ -f Cargo.toml ]; then
  cargo check -q 2>&1 | tail -20
  [ "${PIPESTATUS[0]}" -eq 0 ] || { echo "CARGO CHECK FAILED"; exit 1; }
else
  echo "no Cargo.toml yet: environment check only"
fi
echo "init ok"
