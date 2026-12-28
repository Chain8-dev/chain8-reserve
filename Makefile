# SPDX-FileCopyrightText: Copyright Logically Magic Inc. <hello@logicallymagic.com>
# SPDX-FileCopyrightText: Copyright Hamid Jahanzad <Hamid@Jahanzad.com>
# SPDX-FileCopyrightText: Copyright Contributors to the Chain8:Reserve
# SPDX-License-Identifier: Apache-2.0

# Makefile - chain8-reserve (service repo).

SHELL := /bin/bash
CARGO ?= cargo
export SENTIN8_BUILD_PROFILE := $(if $(RELEASE),release,debug)
export SENTIN8_GIT_SHA := $(shell git rev-parse --short HEAD 2>/dev/null)
export SQLX_OFFLINE ?= true

.PHONY: help build test lint openapi clean

help: ## Show this help
	@echo "chain8-reserve (service: chain8:reserve)"
	@grep -E '^[a-z-]+:.*?## .*$$' $(MAKEFILE_LIST) | awk 'BEGIN {FS = ":.*?## "}; {printf "  \033[36m%-12s\033[0m %s\n", $$1, $$2}'

build: ## cargo build
	@$(CARGO) build $(if $(RELEASE),--release)

test: ## cargo test
	@$(CARGO) test $(if $(RELEASE),--release)

lint: ## cargo fmt -- --check
	@$(CARGO) fmt -- --check

openapi: ## Regenerate docs/openapi.json
	@$(CARGO) build
	@./target/$(SENTIN8_BUILD_PROFILE)/chain8-reserve --print-registration --section=openapi > docs/openapi.json

clean: ## cargo clean
	@$(CARGO) clean
