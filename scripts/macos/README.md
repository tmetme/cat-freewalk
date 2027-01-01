# Custom Cursor for macOS

Run `scripts/macos/package.sh` from the repository root on an Apple silicon Mac with the Rust toolchain, Python 3 and Xcode command line tools. The script builds the Rust binary, converts the pixel cat to an icon at all standard sizes, signs the menu bar app and creates a drag-to-install DMG. It mounts the image read-only, copies the app to a temporary folder and checks the signature, metadata and CLI before placing the DMG in `dist/`.

Local builds use an ad hoc signature by default. For a distribution build, set `CC_SIGN_IDENTITY` to your Developer ID Application identity before running the script. This enables secure timestamps for the app and disk image. Signing a build does not submit it to Apple for notarization.

## Test a signed build

Set `CC_TEST_DMG` to the absolute path of the signed DMG built from this checkout.

```sh
scripts/macos/check-dmg.sh "$CC_TEST_DMG"
cargo test --locked -p cat-app signed_image_replaces -- --ignored
```

The update test exercises the bundle swap on an isolated copy, including rejection of an unexpected version and an ad hoc image. It leaves the installed app and user settings untouched.

## Release assets

Keep both `cat-cursor-v<VERSION>-macos-arm64.dmg` and `cat-cursor-v<VERSION>-macos-arm64.tar.gz` in the same stable release alongside the Windows and Linux archives. The standalone updater expects the flat tarball. The app updater checks the release size and SHA-256, requires the DMG and bundle to match the installed Developer ID team and checks the embedded version before swapping the app for the next launch. Keep configuration and skins outside the bundle.

For a public release, complete notarization and staple the ticket to the DMG before recording its final checksum. Verify the final image again after stapling.
