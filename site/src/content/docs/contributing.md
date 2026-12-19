---
title: Contributing
description: "How to contribute to spaserve: report bugs, suggest features, improve documentation, and send focused pull requests."
---

Thanks for taking the time to help improve spaserve! Contributions of all sizes
are welcome — bug reports, feature ideas, documentation fixes and code changes.

## Ways to help

- **Found a bug?** Open an issue with steps to reproduce, what you expected and
  what happened instead.
- **Have an idea?** Start an issue to discuss it before writing a large change.
- **Improve the docs?** Typos, clearer examples and missing details are all
  valuable pull requests.
- **Send code?** Keep pull requests small and focused on one change.

## Making a code change

You'll need the Rust toolchain (for the server) and Node.js 24 (for this
documentation site).

```sh
# Clone and run the checks
git clone https://github.com/llonchj/spaserve.git
cd spaserve
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

Run the server against a local build while you work:

```sh
cargo run --release -- --root ./public --watch true
```

See the [Development guide](/spaserve/development/) for the project layout and
how tests are organized.

## Improving this website

The landing page and documentation live in `site/` and are built with Astro and
Starlight.

```sh
cd site
npm install
npm run dev    # preview at http://localhost:4321/spaserve/
npm run build  # production build in site/dist
```

Changes under `site/` deploy automatically to GitHub Pages when merged into
`main`.

## Pull request checklist

- [ ] The change is focused and explained in the PR description.
- [ ] `cargo fmt --check`, `cargo clippy` and `cargo test` pass.
- [ ] New flags or behavior are documented and covered by tests.
- [ ] `cd site && npm run build` passes when the docs changed.
- [ ] No secrets or unrelated formatting changes are included.

## License

By contributing, you agree that your contributions are licensed under the
[MIT License](https://github.com/llonchj/spaserve/blob/main/LICENSE).
