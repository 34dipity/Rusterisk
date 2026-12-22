# Contributing

Open an issue describing the behavior, why it matters, and how to observe it.
Use an isolated configuration and omit credentials and personal call data from examples.
Report suspected vulnerabilities through the [security policy](SECURITY.md).

Build the server and CLI from the repository root for development.

```sh
mise install
mise x -- cargo build --locked --package rusterisk-server --package rusterisk-cli
```

Run the complete fast checks before each push.
GitHub Actions repeats the product tests on Linux and leaves the other checks to your machine.

```sh
mise x -- just check
mise x -- just security
```

Use the [phone contract](docs/compatibility.md) to choose assertions for registered phones and trunks.
Trace the expected behavior to the [protocol rules](docs/protocol-requirements.md).
Explain which endpoint acts and when the rule applies.
Include a case that would fail under a competing interpretation.
Run `./target/debug/rusterisk demo` to try a call between browser tabs.
Check the [office settings](examples/office/rusterisk.toml) with `./target/debug/rusterisk --config-dir examples/office --check-config --explain`.
Exercise audio changes with the [reference comparisons](docs/reference-comparisons.md).
Use the [core verification guide](docs/core-verification.md) to check call control with Kani, Miri, and mutation tests.
