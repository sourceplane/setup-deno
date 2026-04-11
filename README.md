# tinx provider: setup-deno

`setup-deno` is a production-oriented tinx provider implemented in Rust that installs the Deno CLI into a tinx-managed bin directory.

## Features

- Linux + macOS support for `amd64` and `arm64`
- Stateless, idempotent installs
- Verifies downloaded archive checksum from official Deno release checksums
- Provider + runtime hook manifests in Kubernetes-style YAML
- OCI packaging for GHCR (`ghcr.io/<org>/setup-deno:v0.1.0`)

## Repository layout

- `src/main.rs` — provider runtime implementation
- `provider/provider.yaml` — tinx `Provider` manifest
- `provider/runtime-hooks.yaml` — tinx runtime hook example
- `packaging/` — OCI artifact metadata and Dockerfile
- `scripts/package-oci.sh` — local OCI build helper
- `scripts/push-oci.sh` — local OCI push helper
- `scripts/test-runtime.sh` — local validation (`deno --version`)
- `examples/workspace.tinx.yaml` — sample tinx workspace config

## Local development

```bash
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
./scripts/test-runtime.sh
```

## Provider usage

1. Publish artifact to GHCR:

```bash
./scripts/package-oci.sh ghcr.io/<org>/setup-deno:v0.1.0
./scripts/push-oci.sh ghcr.io/<org>/setup-deno:v0.1.0
```

2. Reference provider in tinx workspace manifest:

```yaml
apiVersion: tinx.sourceplane.ai/v1alpha1
kind: Workspace
metadata:
  name: deno-sample
spec:
  providers:
    - name: setup-deno
      ref: ghcr.io/<org>/setup-deno:v0.1.0
```

3. When tinx resolves runtime, `setup-deno` installs `deno` to `${TINX_BIN_DIR}` and runtime PATH should include that directory.

## Release process (`v0.x.x`)

- Tag and push:

```bash
git tag v0.1.0
git push origin v0.1.0
```

- CI builds/tests provider, publishes OCI image to GHCR, and creates a GitHub release.
- `provider-ghcr-e2e` also validates tinx-native packaging with `tinx release` and installs the published artifact from GHCR.

## GitHub bootstrapping commands

Use `gh` CLI to create and initialize the remote repo:

```bash
gh repo create tinx-provider-setup-deno --public --source=. --remote=origin --push
```

Then create/merge iterative PRs (bootstrap, core logic, packaging, CI/CD, testing) with `gh pr create`.

## License

Apache-2.0
