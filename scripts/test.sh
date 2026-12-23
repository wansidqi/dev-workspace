#!/usr/bin/env bash
# Runs the tests against the local MySQL; each test gets a throwaway database.
# The password comes from the OS keychain.
set -euo pipefail
password=$(secret-tool lookup service devspace username mysql)
DEVSPACE_TEST_MYSQL="${DEVSPACE_TEST_MYSQL:-127.0.0.1:3306:devspace:$password}" exec cargo test "$@"
