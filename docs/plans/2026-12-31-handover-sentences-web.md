# Web handovers before Python removal (#3491)

- **Hypothesis**: Comparing each documented web request with the ledger and the server finds valid requests that nobody planned for before Python removal.
- **Measurement**: Count native, decided, missing and old text below. Run `cargo test -p careerbrew-web --test handover_sentences` on hosted Linux.
- **Success**: Every sentence has a result, 0 missing requests lack a repair or issue, and 0 sentences say Python answers a native request.
- **Pivot**: Above 10 missing requests, stop repairs and group issues by route before removal.
- **Anchor**: #3488, #3490, the input handover ledger (#1828) and #2767, December 2026.
