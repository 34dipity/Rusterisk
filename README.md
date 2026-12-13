# Rusterisk

Connect phones and browser tabs by extension and route outside calls by number.

## Installation

```sh
mise install
mise x -- cargo build --locked --package rusterisk-server --bin rusterisk
```

## Usage

```sh
./target/debug/rusterisk demo
# Open the address in the terminal and follow the link to phone 102.
# Call 102 from phone 101 and answer in the second tab.
```

## Documentation

[Read the documentation](docs/README.md).

## License

Licensed under the [Apache License, Version 2.0](LICENSE-APACHE) or the [Massachusetts Institute of Technology (MIT) license](LICENSE-MIT), at your option.

Contributions use both licenses unless you state other terms.
