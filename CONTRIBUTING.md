# Contributing

Bug reports, documentation fixes and new agent adapters are welcome. Issues and pull requests may be written in English, Korean, Chinese or Japanese.

For a large change, open an issue first so the approach can be agreed before you write the code. Report vulnerabilities as described in [SECURITY.md](SECURITY.md), not in a public issue.

## Development

Install a stable Rust toolchain, then run the same checks as CI:

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

The tests do not need an agent CLI or an account. If you change how a CLI is launched or parsed, also run it against the real CLI and give the CLI version and operating system in the pull request.

## Adding an agent

1. Implement `AgentAdapter` in its own file under `src/adapter/`; `gemini.rs` is a compact example.
2. Register it in `src/main.rs`.
3. Add event parser tests using representative CLI output, with account details removed.
4. Make each permission profile enforce at least the restrictions its name promises. Leave out profiles that the CLI cannot enforce.
5. Update the agent, permission and feature tables in the READMEs.

## Documentation

`README.md` is the source text. When you change it, update `README.ko.md`, `README.zh-CN.md` and `README.ja.md` too. If you cannot write one of the languages, say so in the pull request.

The documentation site is generated from these four files. To preview it:

```sh
pip install -r site/requirements.txt
python site/build.py _site
python -m http.server --directory _site
```

## License

Contributions are licensed under the [MIT License](LICENSE).
