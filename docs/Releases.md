# Releases

The [Build and release workflow](../.github/workflows/release.yml) validates pushes and pull requests targeting either `develop` or `main`. Only pushes to `main` can create release PRs or publish versions. Run the workflow manually in GitHub Actions to test packaging.

## Check the builds

Each runner uses the [pinned Rust toolchain](../rust-toolchain.toml) and the committed lockfile. It runs the tests in release mode, builds the executable and uploads its packages as workflow artifacts.

| Target | Downloads | Packaging |
| --- | --- | --- |
| macOS on Apple Silicon | ZIP containing the ad hoc signed app | [App bundle](../bundle-macos.mjs) |
| Windows x64 | Portable ZIP and unsigned per-user installer | [Inno Setup](../packaging/windows.iss) |
| Ubuntu 24.04 x64 | Debian package and AppImage | [Linux packaging script](../packaging/linux.sh) |

## Publish a version

1. Enable **Allow GitHub Actions to create and approve pull requests** under the repository’s **Settings → Actions → General → Workflow permissions**.
2. Use conventional commits on `develop`. When the changes are ready, open a PR from `develop` into `main`. Wait for all three platform builds to pass, then use **Create a merge commit** to preserve the commit history.
3. After the builds on `main` pass, release-please reads those commits and maintains a separate PR with the version bump and changelog. The [configuration](../release-please-config.json) and [version manifest](../.release-please-manifest.json) track the Rust package at the repository root.
4. Review the version, Cargo lockfile and changelog. Merge the release PR when ready to publish.
5. Verify the resulting run on `main`. The release job creates the GitHub release and uploads the five packages from that run. Confirm all five downloads on the [release page](https://github.com/atheros/multi-launcher/releases).
6. Merge `main` back into `develop` to bring the released version and changelog into the next development cycle.
