# Releases

The [Build and release workflow](../.github/workflows/release.yml) validates pushes and pull requests targeting either `develop` or `main`. Only pushes to `main` can create release PRs or publish versions. Run the workflow manually in GitHub Actions to test packaging.

## Check the builds

Each runner uses the [pinned Rust toolchain](../rust-toolchain.toml) and the committed lockfile. It runs the tests in release mode, builds the executable and uploads its packages as workflow artifacts.

| Target | Downloads | Packaging |
| --- | --- | --- |
| macOS on Apple Silicon | ZIP containing the ad hoc signed app | [App bundle](../bundle-macos.mjs) |
| Windows x64 | Portable ZIP and unsigned per-user installer | [Inno Setup](../packaging/windows.iss) |
| Ubuntu 24.04 x64 | Debian package and AppImage | [Linux packaging script](../packaging/linux.sh) |

## In-app updates

The package build on pushes to `main` sets `MULTI_LAUNCHER_RELEASE=1` at compile time. Local builds, PRs, pushes to `develop` and manual workflow runs keep the release-page link only. Users of versions released before this feature must install an update-capable version manually once.

The app embeds [the changelog](../CHANGELOG.md) for **Help → What’s new**. Only official release builds show it automatically and update `last_seen_version` next to `workspace.json`. With a configured workspace, verify that both an in-app update and a manual upgrade show the notes once. Relaunch to check that the dialog stays closed, then reopen it from Help. On a fresh install, verify that setup takes precedence.

The updater follows the public latest-release redirect and downloads assets for that exact tag over HTTPS. Keep the five package names in sync with [the updater](../src/updates/install). The release job creates `SHA256SUMS` from the final packages using bare filenames. A missing, ambiguous or mismatched checksum blocks installation. This detects corruption and relies on the same GitHub release for both files. It does not provide an independent publisher signature.

To smoke-test a release, start the previous update-capable version in a disposable installation on each platform. Use **Help → Check for Updates → Download update → Install and restart**. Verify the version in **About Multi-Launcher**, the installation location and the workspace after relaunch. Check both Windows formats and both Linux formats, including cancellation of the Debian authorization prompt.

## Publish a version

1. Enable **Allow GitHub Actions to create and approve pull requests** under the repository’s **Settings → Actions → General → Workflow permissions**.
2. Use conventional commits on `develop`. When the changes are ready, open a PR from `develop` into `main`. Wait for all three platform builds to pass, then use **Create a merge commit** to preserve the commit history.
3. After the builds on `main` pass, release-please reads those commits and maintains a separate PR with the version bump and changelog. The [configuration](../release-please-config.json) and [version manifest](../.release-please-manifest.json) track the Rust package at the repository root.
4. Review the version, Cargo lockfile and changelog. Merge the release PR when ready to publish.
5. Verify the resulting run on `main`. Confirm the five packages and `SHA256SUMS` on the [release page](https://github.com/atheros/multi-launcher/releases). With all six files in one directory, run `sha256sum --check SHA256SUMS` on Linux.
6. Merge `main` back into `develop` to bring the released version and changelog into the next development cycle.
