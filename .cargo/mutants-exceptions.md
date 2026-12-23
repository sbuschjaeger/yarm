# Mutation Testing Exceptions

Every surviving mutant in diff-scoped `cargo mutants --in-diff` (Tier 1) fails CI
unless it is either:
1. Killed by adding or strengthening a test (preferred), or
2. Explicitly documented below with a plain-English reason and approved via `CODEOWNERS`.

## Format

Each entry must list:
- **Location:** `file:line` and function name
- **Mutant:** exact mutation description from `cargo mutants`
- **Reason:** why this mutant is equivalent, unreachable, or covered only by GUI/integration fixtures
- **Alternative coverage:** which integration/UI test or review covers it

## Active Exceptions

*None currently.*
