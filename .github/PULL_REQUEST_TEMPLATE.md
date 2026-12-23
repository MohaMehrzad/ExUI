## Summary

Describe what this pull request changes and why.

## Type of Change

- [ ] Bug fix
- [ ] Feature
- [ ] UI / UX improvement
- [ ] Documentation / CI
- [ ] Refactor / maintenance

## Verification Checklist

- [ ] `make check` passes (`rustfmt` + strict `clippy`)
- [ ] `make test` passes (Rust workspace tests + web `typecheck`, `lint`, and Vitest)
- [ ] `make e2e` passes (required for UI, protocol, or packaging changes)
- [ ] Updated generated TypeScript types under `web/lib/types/generated/` (if `ts-rs` types changed)
- [ ] No local paths, credentials, tokens, or private transcripts added
- [ ] Screenshots attached (for visible UI changes)
