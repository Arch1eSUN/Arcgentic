# Releasing

For the maintainer. Pushing, tagging and publishing are a decision each time.

1. Set the version in `Cargo.toml`, `package.json` and the plugin manifests, and write
   `docs/releases/v<version>.md`. `tests/release.rs` checks that they agree and that a final version
   has no install command left that leads to a beta.
2. Both gates pass: `arcgentic gate lint` and `arcgentic gate test`.
3. `arcgentic doctor --live`, built from this commit, passes on the current ChatGPT app.
4. Push `main` and wait until its check on GitHub is green. The plugin marketplaces read `main`, so
   whoever updates the plugin has the new skills from here on. Go on without a break.
5. Create the GitHub release with the tag `v<version>` on that commit and the notes as its text. It
   starts both publishing workflows. npm gives a version with a `-` the tag `beta`, any other `latest`.
   A version number cannot be used twice.
6. Install from PyPI and npm with the commands in the README, and check `arcgentic --version`. npm can
   take some minutes to list a new version.
7. Upload the Agensi listing and check that the command in the MCPVault listing still starts the server.

A beta is pushed to its own branch instead of `main` and released as a pre-release.

For 3.0.0 only: `main` has no commits that `v3` lacks, so it moves forward to `v3` without a merge.
Keep the `v3` branch. The README of the beta on PyPI and npm, and plugins installed during the beta,
point to it.
