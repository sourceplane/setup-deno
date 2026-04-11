# Architecture Review

## Capability fit

tinx is a strong fit for the distribution side of this provider:

- OCI packaging gives `setup-deno` a portable, registry-native delivery model.
- Workspace aliases make it easy to expose the provider as `deno`.
- Provider `spec.env` and `spec.path` are enough to wire the launcher into the workspace runtime.
- The lock file means a workspace using `ghcr.io/sourceplane/setup-deno:latest` still converges to a reproducible digest after sync.

For a setup-style toolchain provider, though, the fit is only partial. The provider binary has to emulate lifecycle phases that tinx does not yet model directly.

## Gaps and limitations

### 1. No explicit toolchain lifecycle

Today a provider is just an executable plus metadata. That works well for self-contained tools, but a setup-style provider really wants:

- `resolve`: turn `latest` or a channel into a concrete upstream version
- `install`: materialize content into a cache
- `activate`: publish paths and environment into the workspace runtime

Because tinx lacks those phases, `setup-deno` has to do all three during process startup.

### 2. No alias-scoped provider inputs in the workspace manifest

There is no native `providers.<alias>.with` or equivalent configuration object. That means a workspace cannot currently say:

```yaml
providers:
  deno:
    source: ghcr.io/sourceplane/setup-deno:latest
    with:
      version: v2.7.12
```

As a result, the cleanest declarative versioning story is to encode the default Deno version in the provider artifact tag itself.

### 3. `tinx release` is build-strategy aware, but still mostly Go-shaped

`tinx pack` is language-agnostic, and `tinx release --skip-build` gives us a solid bridge for Rust. But first-class release flows still assume tinx either builds Go directly or delegates to GoReleaser. A generic external-build strategy would make non-Go providers feel native.

### 4. No dependency graph between providers

If one provider depends on another provider's runtime artifacts or environment contract, tinx has no explicit dependency graph or ordering model beyond alias iteration. `setup-deno` avoids the issue by being self-sufficient, but more complex toolchains will hit this quickly.

### 5. Global environment merge semantics are too coarse

tinx currently fails when two providers set the same environment variable to different values. That is safe, but toolchain providers often need alias-local activation, overlays, or scoped environment exports that do not conflict globally.

### 6. Content-addressable provider storage is not the same as content-addressable toolchain storage

The provider store is content-addressed by provider metadata and OCI digest, but the Deno payload installed by this launcher is a second layer of cached content inside the provider home. That works, but tinx does not yet have a first-class cache model for upstream toolchains.

### 7. OCI artifacts are provider-wide, not platform-selective at install time

tinx packages a single provider artifact that contains all declared platform binaries. That is fine for small launchers. For large runtime providers it can become inefficient, especially if future providers bundle full toolchains instead of downloading them lazily.

## Recommendations

### 1. Add a first-class `toolchain` provider kind

Introduce a provider kind that explicitly models:

- `resolve`
- `materialize`
- `activate`

That would let tinx cache upstream toolchains before command execution and keep the launcher path thin.

### 2. Extend the workspace manifest with alias-scoped inputs

Add something like:

```yaml
providers:
  deno:
    source: ghcr.io/sourceplane/setup-deno:latest
    with:
      version: latest
      installRoot: workspace
```

Then record the resolved values in `tinx.lock` so setup-style providers remain reproducible.

### 3. Separate provider identity from resolved toolchain identity

The lock file should be able to capture both:

- the provider artifact digest
- the resolved upstream toolchain version or digest

That would give tinx a clean model for channels like `latest`, `stable`, or `lts`.

### 4. Add a first-class cache API and cache roots

Providers should be able to request a tinx-managed cache root rather than mutating their provider store directly. That would make cache eviction, reuse, and integrity verification consistent across providers.

### 5. Introduce alias-local activation semantics

Allow providers to export environment and paths scoped to a single alias, rather than forcing every provider contribution into one shared environment map.

### 6. Make release backends pluggable

Keep `tinx pack` as the common packaging core, but let `tinx release` accept a generic builder contract such as:

- external shell command
- cargo
- npm
- Go
- GoReleaser

That would make non-Go providers first-class citizens without forcing them through `--skip-build`.

### 7. Add provider dependency and ordering metadata

Even a lightweight `requires` graph would help future providers compose safely, especially for toolchains that layer wrappers, plugins, certificate bundles, or policy packs.

## Bottom line

tinx already has the right distribution primitive for this problem: OCI-native providers composed in a workspace. What it lacks is a native lifecycle and config model for setup-style toolchain providers. `setup-deno` works well today as a Rust launcher provider, but the recommendations above would let tinx support this pattern directly and scale it to larger, more composable CNCF-style runtimes.
