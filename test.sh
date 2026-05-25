#!/bin/bash
# Helper script to run tests on the host target
# Usage: ./test.sh [args...]

cargo test --target x86_64-unknown-linux-gnu --features std --lib "$@"
