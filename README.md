# setup-deno

`setup-deno` is a Rust tinx provider that makes Deno feel like a native workspace runtime instead of a one-shot setup script.

The provider binary is the executable tinx places on `PATH`. On first use it resolves the configured Deno release, downloads the matching upstream archive, verifies the published checksum, installs the binary into the tinx provider store, and then delegates the CLI invocation to the real `deno` binary.

## Why this shape

tinx providers are packaged binaries plus metadata. They do not currently have explicit `resolve`, `install`, and `activate` lifecycle hooks, and workspace manifests do not expose alias-scoped provider inputs. Given those constraints, the cleanest native fit today is:

- pin the default Deno version in the provider artifact version
- alias the provider as `deno` inside a workspace
- cache the real Deno toolchain under the provider store
- expose that cache through `spec.path` and the alias shim tinx already manages

That keeps the user experience close to GitHub `setup-*` actions while still respecting tinx's runtime model.

## Repository layout

- `tinx.yaml`: tinx provider manifest
- `src/main.rs`: Rust launcher that resolves, installs, and delegates to Deno
- `examples/workspace.tinx.yaml`: declarative workspace example
- `scripts/build-dist.sh`: builds release binaries into tinx's expected dist layout
- `scripts/package-oci.sh`: packages and optionally pushes the OCI artifact with tinx
- `scripts/test-runtime.sh`: host-platform smoke test for the launcher
- `docs/architecture-review.md`: fit analysis, gaps, and recommendations for tinx

## Version model

The provider tag is the default Deno version. For example:

- `ghcr.io/sourceplane/setup-deno:v2.7.12` pins Deno `v2.7.12`
- `ghcr.io/sourceplane/setup-deno:latest` resolves to the latest published provider artifact

Because tinx writes the resolved registry digest into `tinx.lock`, a workspace that starts from `:latest` still becomes reproducible after sync.

The provider also accepts an escape hatch override through `SETUP_DENO_VERSION`, but the recommended declarative model is to pin the provider tag in the workspace manifest.

## Local development

```bash
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
./scripts/test-runtime.sh
```

## Build the OCI layout locally

1. Build the host binary or one or more release targets:

```bash
./scripts/build-dist.sh
```

2. Package the provider as an OCI layout with tinx:

```bash
./scripts/package-oci.sh
```

3. Push the packaged artifact to GHCR:

```bash
./scripts/package-oci.sh ghcr.io/sourceplane/setup-deno:v2.7.12
```

`package-oci.sh` uses `tinx release --skip-build`, so Rust stays responsible for compilation while tinx stays responsible for OCI packaging and registry publishing.

## Workspace usage

Example workspace manifest:

```yaml
apiVersion: tinx.io/v1
kind: Workspace
workspace: deno-sample
providers:
  deno:
    source: ghcr.io/sourceplane/setup-deno:v2.7.12
```

Initialize and run:

```bash
tinx init ./examples/workspace.tinx.yaml
tinx --workspace ./examples -- deno --version
tinx --workspace ./examples -- deno eval 'console.log(Deno.version.deno)'
```

What happens on the first invocation:

1. tinx materializes the `setup-deno` provider binary and places the alias shim in `.workspace/bin/deno`
2. the provider resolves the configured Deno version
3. the provider downloads and verifies the upstream Deno archive
4. the provider installs Deno under `${provider_home}/toolchains/<version>/<target>/bin/deno`
5. the provider updates `${provider_home}/toolchains/current`
6. the provider delegates the original CLI arguments to the installed Deno binary

Subsequent calls are idempotent and reuse the cached toolchain.

## Release process

This repository uses GitHub Actions for CI and tagged releases:

- `ci.yml` runs formatting, linting, unit tests, target checks, and a runtime smoke test
- `release.yml` builds all supported platform binaries, packages them with tinx, pushes the OCI artifact to GHCR, smoke-tests installation from GHCR, and creates a GitHub release

Release tags are expected to match `metadata.version` in `tinx.yaml`.

## Architectural review

The architectural fit analysis and tinx recommendations live in [docs/architecture-review.md](docs/architecture-review.md).

## License

Apache-2.0
