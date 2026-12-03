# Building Deckhand

Windows 10/11 x64.

## You need

* [Rust](https://rustup.rs) 1.88 or newer (MSVC toolchain: `stable-x86_64-pc-windows-msvc`)
* Visual Studio Build Tools with the "Desktop development with C++" workload (the linker and the resource compiler)
* Git

Optional: `ffmpeg` on the PATH, only for importing video.

## One command

```powershell
git clone https://github.com/ivan-cavero/deckhand
cd deckhand
./build.ps1
```

`build.ps1` builds `sdd.exe` and `studio.exe` in release mode, then writes
`dist/deckhand-<version>-windows-x64.zip` and a `.sha256` file next to it. Add `-Test` to run
formatting, clippy and the whole test suite first:

```powershell
./build.ps1 -Test
```

## By hand

```powershell
cargo build --release -p streamdock-daemon -p streamdock-ui
# target/release/studio.exe and target/release/sdd.exe, keep them in one folder
```

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Notes

* The tests never touch your profiles: set `STREAMDOCK_CONFIG_DIR` to point the programs at another folder.
* `studio --screenshot out.png --demo --profile "WARDOGS"` renders one frame without a window or a deck.
* Nothing here sends firmware or boot-logo data to a deck. The one command that writes the boot logo
  is behind an explicit confirmation in the app and a `--confirm` flag in the CLI tools.
