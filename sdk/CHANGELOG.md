# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- WalletAdapter interface for decoupling signing logic from SDK core
- FreighterAdapter for browser-based applications
- KeypairAdapter for CLI, server-side, and testing environments
- Comprehensive documentation for wallet adapters and custom implementations
- Automated npm publishing pipeline for `@lumenflow/sdk` triggered on `sdk/v*` Git tags
- GitHub Actions `release.yml` workflow that runs a dry-run package verification step before publishing to the npm registry
- Semantic-release integration that automatically generates and updates this changelog on each SDK release
- Release pipeline requires the `NPM_TOKEN` repository secret for npm registry authentication

### Changed
- SDK releases are now published automatically on GitHub release tags matching `sdk/v*`, ensuring the published package always matches the release commit and eliminating manual `npm publish` steps