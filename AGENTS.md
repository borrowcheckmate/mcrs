# Agents

Instructions for automated contributors. Humans follow the same rules via CONTRIBUTING.md.

1. Read ARCHITECTURE.md first, then only the modules your task touches.
2. Work from an issue. If the task is not one, propose an issue instead of a large change.
3. Run `cargo test --locked`, `cargo test --locked --features mqtt` and `cargo clippy --locked --all-targets` before declaring work done. Do not weaken tests, lints or the firmware size limit to get there.
4. Every behaviour change ships with tests. Anything between nodes is tested in `repeater/tests/mesh.rs`.
5. Never claim that something works on hardware unless it ran on a board. Say what was simulated and what was not tested.
6. Stay compatible with the MeshCore protocol. Check the official firmware before changing what goes on the air.
7. The firmware is `no_std` and runs for months. Bound every queue, buffer and retry, and don't panic on input from the radio.
8. Keep changes to upstream's files small. No reformatting, renaming or moving code along the way.
9. Aim to keep new files under 500 lines. When one grows a distinct concern, make it a submodule. Don't split upstream's files to get there.
10. Comment only the why that the code can't show. `///` docs on public items.
11. No new dependencies without the checks in CONTRIBUTING.md → Dependencies.
12. No loose notes or documents. Update the existing documents or the issue.
13. No personal data: no real emails, names, home paths, tokens, private keys or repeater locations. Git identity must be a noreply address.
14. PR descriptions: what, why, how tested. Nothing else.
15. ARCHITECTURE.md describes the code as it is, never plans. Update it in the same commit that changes the structure. Plans live in issues.
16. Branch from `develop` and open PRs into it. Never push to `main`, and never open a PR upstream without being asked.
17. Use the `gh` CLI for everything on GitHub: issues, sub-issues, labels, PRs, reviews and CI runs.
