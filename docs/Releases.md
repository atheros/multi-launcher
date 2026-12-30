# Releases

The [Build and release workflow](../.github/workflows/release.yml) validates pushes to `develop` and `main` and pull requests targeting `develop`. Only pushes to `main` can create release PRs or publish versions. Run the workflow manually in GitHub Actions to test packaging.

## Check the builds

Each runner uses the [pinned Rust toolchain](../rust-toolchain.toml) and the committed lockfile. It runs the tests in release mode, builds the executable and uploads its packages as workflow artifacts.

| Target | Downloads | Packaging |
| --- | --- | --- |
| macOS on Apple Silicon | ZIP containing the ad hoc signed app | [App bundle](../bundle-macos.mjs) |
| Windows x64 | Portable ZIP and unsigned per-user installer | [Inno Setup](../packaging/windows.iss) |
| Ubuntu 24.04 x64 | Debian package and AppImage | [Linux packaging script](../packaging/linux.sh) |

## Publish a version

1. Enable **Allow GitHub Actions to create and approve pull requests** under the repository’s **Settings → Actions → General → Workflow permissions**.
2. Use conventional commits. After the builds pass, release-please reads those commits and maintains a pull request with the version bump and changelog. The [configuration](../release-please-config.json) and [version manifest](../.release-please-manifest.json) track the Rust package at the repository root.
3. Review the version, Cargo lockfile and changelog. Merge the release PR when ready to publish.
4. Verify the resulting run on `main`. The release job creates the GitHub release and uploads the five packages from that run. Confirm all five downloads on the [release page](https://github.com/atheros/multi-launcher/releases).
