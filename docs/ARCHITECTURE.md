---
title: Repository Architecture
description: Standard directory layout, single-source-of-truth documentation, script conventions, and monorepo scaling.
status: accepted
owner: platform
updated: 2026-12-20
tags: [architecture, layout, monorepo, scripts]
source_of_truth_for: [repo directory structure, script invariants, hierarchical AGENTS.md]
---

# Repository Architecture

## Root & Directory Discipline

- **Root**: Only `README.md`, `AGENTS.md`, `LICENSE`, `.gitignore`, and language/build manifests (`Cargo.toml`, `package.json`, `pyproject.toml`).
- **`docs/`**: All human and agent reference docs, architecture notes, and ADRs (`docs/adr/NNNN-slug.md` for hard-to-reverse decisions).
- **`scripts/`**: All operational scripts (`verify.sh`, `setup.sh`, `deploy.sh`, `bench.sh`).
- **`src/` & `tests/`**: Source code and offline tests (using temporary directories outside the repo root when testing config discovery, never mutating live host state).
- **Acyclic dependency flow**: Enforce one-way imports across layers/packages (e.g., `core` → `protocol` → `server`/`app`). Never create reverse or circular dependencies between packages.

## Single Source of Truth

Each topic owns one file in `docs/`. Cross-link to the owning file instead of duplicating option tables, CLI flags, or architecture diagrams across `README.md` and `AGENTS.md`.

## Scaling to Monorepos

Agents resolve the `AGENTS.md` closest to the file being edited:

- **Root `AGENTS.md`**: Shared git rules, toolchains, global security invariants, and package index.
- **Subdirectory `AGENTS.md`** (e.g., `apps/web/AGENTS.md`, `crates/core/AGENTS.md`): Package-specific commands, local architecture seams, and UI/runtime constraints.

## Script Conventions

Every script in `scripts/` must:

1. Start with `#!/usr/bin/env bash` and `set -euo pipefail`.
2. Be executable (`chmod +x`) and pass `bash -n`.
3. Validate required tools and arguments up front with actionable errors.
4. Be idempotent and non-destructive by default (require `--force` or `--apply` before overwriting user files or mutating state).
