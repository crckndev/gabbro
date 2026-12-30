# Contributing

Bug reports and pull requests are welcome. Never put a Discord token, a password or a private message in either.

## Build and test

You need Rust, Visual Studio's C++ tools and LLVM; [building.md](docs/building.md#windows) lists them. In
**Developer PowerShell for VS**:

```powershell
$env:Path = "C:\Program Files\LLVM\bin;$env:Path"
$env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin"
cargo build --locked --profile fast
cargo test --locked --profile fast -p yapfast-iced --lib menus
```

The `fast` profile is for testing; `cargo build --release` makes the program people download and takes much longer.
Some screen tests still describe Yapfast's look from before Gabbro changed it and fail for that reason.

`testing/fake_discord.ts` (run with Bun) is a pretend Discord on your own computer. Use it instead of a real account where you can.

## Lint and formatting

Run `cargo fmt --all` and fix the compiler's warnings in the crates you changed. [code-style.md](docs/code-style.md)
has the rest. The code in `vendor/` belongs to other projects, so leave its formatting alone.

## Dependency changes

Commit `Cargo.lock` with `Cargo.toml`. Run `cargo audit` and `cargo machete`, and check that a new library's licence
fits the GPL v3.

## Pull requests

Keep each one to a single change, say what was wrong and how you tested it, and add a test for a bug you fixed.
There are no automatic checks on GitHub yet, so run them yourself. By sending a change you agree to publish it under the
[GNU GPL v3](LICENSE) or later.

A fix that isn't about Gabbro's look may help [Yapfast](https://github.com/yapfast/yapfast) too.
