use std::env;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{anyhow, bail, Context, Result};
use reqwest::blocking::Client;
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, AUTHORIZATION, USER_AGENT};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use zip::ZipArchive;

const RELEASE_DOWNLOAD_BASE: &str = "https://github.com/denoland/deno/releases/download";
const RELEASES_API_BASE: &str = "https://api.github.com/repos/denoland/deno/releases";
const LOCK_WAIT_TIMEOUT: Duration = Duration::from_secs(60);
const LOCK_RETRY_DELAY: Duration = Duration::from_millis(150);
const LOCK_STALE_AFTER: Duration = Duration::from_secs(600);

fn main() {
    match run(env::args_os()) {
        Ok(RunOutcome::Completed) => {}
        Ok(RunOutcome::Exit(code)) => process::exit(code),
        Err(err) => {
            eprintln!("[setup-deno] error: {err:#}");
            process::exit(1);
        }
    }
}

#[derive(Debug, Clone)]
struct Config {
    install_root: PathBuf,
    current_link: PathBuf,
    default_version: String,
    version_override: Option<String>,
    strict_checksum: bool,
    github_token: Option<String>,
    release_download_base: String,
    releases_api_base: String,
    user_agent: String,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Invocation {
    install_only: bool,
    print_installed_path: bool,
    print_resolved_version: bool,
    forwarded_args: Vec<OsString>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Toolchain {
    version: String,
    deno_path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunOutcome {
    Completed,
    Exit(i32),
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
}

impl Config {
    fn from_env() -> Result<Self> {
        let provider_home = env_path("SETUP_DENO_PROVIDER_HOME")
            .or_else(|| env_path("TINX_PROVIDER_HOME"))
            .unwrap_or(default_provider_home()?);
        let install_root =
            env_path("SETUP_DENO_INSTALL_ROOT").unwrap_or_else(|| provider_home.join("toolchains"));
        let current_link =
            env_path("SETUP_DENO_CURRENT_LINK").unwrap_or_else(|| install_root.join("current"));

        Ok(Self {
            install_root,
            current_link,
            default_version: env_value("SETUP_DENO_DEFAULT_VERSION")
                .unwrap_or_else(|| "latest".to_string()),
            version_override: env_value("SETUP_DENO_VERSION").or_else(|| env_value("DENO_VERSION")),
            strict_checksum: env_bool("SETUP_DENO_STRICT_CHECKSUM").unwrap_or(true),
            github_token: env_value("GITHUB_TOKEN").or_else(|| env_value("GH_TOKEN")),
            release_download_base: env_value("SETUP_DENO_RELEASE_DOWNLOAD_BASE")
                .unwrap_or_else(|| RELEASE_DOWNLOAD_BASE.to_string()),
            releases_api_base: env_value("SETUP_DENO_RELEASES_API_BASE")
                .unwrap_or_else(|| RELEASES_API_BASE.to_string()),
            user_agent: format!("sourceplane/setup-deno/{}", env!("CARGO_PKG_VERSION")),
        })
    }
}

fn run(args: impl IntoIterator<Item = OsString>) -> Result<RunOutcome> {
    let config = Config::from_env()?;
    let invocation = parse_invocation(args);
    let client = build_http_client(&config)?;

    let requested_version = config
        .version_override
        .as_deref()
        .unwrap_or(&config.default_version);
    let resolved_version = resolve_version(&client, &config, requested_version)?;
    let toolchain = ensure_toolchain(&client, &config, &resolved_version)?;

    if invocation.print_resolved_version {
        println!("{}", toolchain.version);
        return Ok(RunOutcome::Completed);
    }
    if invocation.print_installed_path {
        println!("{}", toolchain.deno_path.display());
        return Ok(RunOutcome::Completed);
    }
    if invocation.install_only {
        println!(
            "[setup-deno] ready {} at {}",
            toolchain.version,
            toolchain.deno_path.display()
        );
        return Ok(RunOutcome::Completed);
    }

    delegate_to_deno(&toolchain.deno_path, invocation.forwarded_args)
}

fn parse_invocation(args: impl IntoIterator<Item = OsString>) -> Invocation {
    let mut invocation = Invocation::default();

    for arg in args.into_iter().skip(1) {
        match arg.to_str() {
            Some("--setup-deno-install-only") => invocation.install_only = true,
            Some("--setup-deno-print-installed-path") => invocation.print_installed_path = true,
            Some("--setup-deno-print-resolved-version") => invocation.print_resolved_version = true,
            _ => invocation.forwarded_args.push(arg),
        }
    }

    invocation
}

fn default_provider_home() -> Result<PathBuf> {
    Ok(env::current_dir()
        .context("failed to resolve current working directory")?
        .join(".tinx")
        .join("providers")
        .join("setup-deno-dev"))
}

fn build_http_client(config: &Config) -> Result<Client> {
    let mut headers = HeaderMap::new();
    headers.insert(
        ACCEPT,
        HeaderValue::from_static("application/vnd.github+json"),
    );
    headers.insert(
        USER_AGENT,
        HeaderValue::from_str(&config.user_agent).context("invalid user-agent header")?,
    );
    if let Some(token) = &config.github_token {
        let value = format!("Bearer {token}");
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_str(&value).context("invalid authorization header")?,
        );
    }

    Client::builder()
        .default_headers(headers)
        .build()
        .context("failed to build HTTP client")
}

fn resolve_version(client: &Client, config: &Config, input: &str) -> Result<String> {
    if input.trim().eq_ignore_ascii_case("latest") {
        return fetch_latest_version(client, config);
    }
    normalize_version(input)
}

fn normalize_version(input: &str) -> Result<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        bail!("version must not be empty");
    }
    if trimmed.starts_with('v') {
        return Ok(trimmed.to_string());
    }
    Ok(format!("v{trimmed}"))
}

fn fetch_latest_version(client: &Client, config: &Config) -> Result<String> {
    let api_url = format!("{}/latest", config.releases_api_base.trim_end_matches('/'));
    match client.get(&api_url).send() {
        Ok(response) => {
            let response = response
                .error_for_status()
                .with_context(|| format!("latest release lookup failed at {api_url}"))?;
            let release: GitHubRelease = response
                .json()
                .context("failed to decode GitHub latest release payload")?;
            normalize_version(&release.tag_name)
        }
        Err(api_err) => {
            let redirect_target = client
                .get("https://github.com/denoland/deno/releases/latest")
                .send()
                .context("failed to resolve latest deno release via redirect fallback")?
                .url()
                .to_string();
            let version = redirect_target
                .rsplit('/')
                .next()
                .ok_or_else(|| anyhow!("could not parse latest version from redirect URL"))?;
            normalize_version(version)
                .with_context(|| format!("GitHub API failed first: {api_err}"))
        }
    }
}

fn ensure_toolchain(client: &Client, config: &Config, version: &str) -> Result<Toolchain> {
    let target = deno_target()?;
    let version_root = config.install_root.join(version).join(target);
    let deno_path = version_root.join("bin").join("deno");

    if installed_deno_version(&deno_path)? == Some(version.to_string()) {
        ensure_current_link(&config.current_link, &version_root)?;
        return Ok(Toolchain {
            version: version.to_string(),
            deno_path,
        });
    }

    fs::create_dir_all(&config.install_root).with_context(|| {
        format!(
            "failed to create install root {}",
            config.install_root.display()
        )
    })?;

    let lock_path = config
        .install_root
        .join(".locks")
        .join(format!("{version}-{target}.lock"));
    let _lock = InstallLock::acquire(&lock_path)?;

    if installed_deno_version(&deno_path)? == Some(version.to_string()) {
        ensure_current_link(&config.current_link, &version_root)?;
        return Ok(Toolchain {
            version: version.to_string(),
            deno_path,
        });
    }

    let archive_name = format!("deno-{target}.zip");
    let archive_url = format!(
        "{}/{}/{}",
        config.release_download_base.trim_end_matches('/'),
        version,
        archive_name
    );
    let checksum_url = format!(
        "{}/{}/{}.sha256sum",
        config.release_download_base.trim_end_matches('/'),
        version,
        archive_name
    );

    println!("[setup-deno] downloading {archive_url}");
    let zip_bytes = download_bytes(client, &archive_url)
        .with_context(|| format!("failed to download deno archive from {archive_url}"))?;
    let archive_hash = sha256_hex(&zip_bytes);

    if let Err(err) = verify_checksum(client, &checksum_url, &archive_name, &archive_hash) {
        if config.strict_checksum {
            return Err(err);
        }
        eprintln!("[setup-deno] warning: {err:#}");
    }

    let temp_root = temp_install_root(&config.install_root, version, target);
    if temp_root.exists() {
        fs::remove_dir_all(&temp_root)
            .with_context(|| format!("failed to clear temp dir {}", temp_root.display()))?;
    }
    fs::create_dir_all(temp_root.join("bin"))
        .with_context(|| format!("failed to create temp dir {}", temp_root.display()))?;
    install_zip_binary(&zip_bytes, &temp_root.join("bin").join("deno"))?;

    if version_root.exists() {
        fs::remove_dir_all(&version_root)
            .with_context(|| format!("failed to replace {}", version_root.display()))?;
    }
    if let Some(parent) = version_root.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    fs::rename(&temp_root, &version_root).with_context(|| {
        format!(
            "failed to move toolchain from {} to {}",
            temp_root.display(),
            version_root.display()
        )
    })?;
    ensure_current_link(&config.current_link, &version_root)?;

    println!(
        "[setup-deno] installed {} for {} at {}",
        version,
        target,
        deno_path.display()
    );

    Ok(Toolchain {
        version: version.to_string(),
        deno_path,
    })
}

fn temp_install_root(install_root: &Path, version: &str, target: &str) -> PathBuf {
    install_root.join(format!(".tmp-{version}-{target}-{}", process::id()))
}

fn verify_checksum(
    client: &Client,
    checksum_url: &str,
    archive_name: &str,
    archive_hash: &str,
) -> Result<()> {
    println!("[setup-deno] downloading checksum {checksum_url}");
    let checksum_bytes = download_bytes(client, checksum_url)
        .with_context(|| format!("unable to fetch checksum at {checksum_url}"))?;
    let checksum_text =
        String::from_utf8(checksum_bytes).context("checksum payload was not valid UTF-8")?;
    let expected = parse_checksum_text(&checksum_text, archive_name)
        .ok_or_else(|| anyhow!("no checksum entry for {archive_name}"))?;

    if expected != archive_hash {
        bail!("checksum mismatch for {archive_name}: expected {expected}, got {archive_hash}");
    }

    println!("[setup-deno] checksum verified for {}", archive_name);
    Ok(())
}

fn parse_checksum_text(checksum_text: &str, filename: &str) -> Option<String> {
    checksum_text.lines().find_map(|line| {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return None;
        }

        let mut parts = trimmed.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next();

        match name {
            Some(candidate) if candidate == filename => Some(hash.to_string()),
            None => Some(hash.to_string()),
            _ => None,
        }
    })
}

fn download_bytes(client: &Client, url: &str) -> Result<Vec<u8>> {
    let mut response = client
        .get(url)
        .send()
        .with_context(|| format!("request failed for {url}"))?
        .error_for_status()
        .with_context(|| format!("unsuccessful response for {url}"))?;

    let mut bytes = Vec::new();
    response
        .copy_to(&mut bytes)
        .with_context(|| format!("failed to read response body from {url}"))?;
    Ok(bytes)
}

fn install_zip_binary(zip_bytes: &[u8], deno_path: &Path) -> Result<()> {
    let reader = Cursor::new(zip_bytes);
    let mut zip = ZipArchive::new(reader).context("archive is not a valid zip")?;

    let mut has_deno = false;
    let mut has_deno_exe = false;
    for name in zip.file_names() {
        if name == "deno" {
            has_deno = true;
        } else if name == "deno.exe" {
            has_deno_exe = true;
        }
    }
    let entry_name = if has_deno {
        "deno"
    } else if has_deno_exe {
        "deno.exe"
    } else {
        bail!("zip archive does not contain deno binary");
    };
    let mut deno_entry = zip
        .by_name(entry_name)
        .with_context(|| format!("failed to read {entry_name} from archive"))?;

    if let Some(parent) = deno_path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    let tmp_path = deno_path.with_extension("tmp");
    let mut output = File::create(&tmp_path)
        .with_context(|| format!("failed to open temp binary {}", tmp_path.display()))?;
    std::io::copy(&mut deno_entry, &mut output).context("failed to extract binary data")?;
    output.flush().context("failed to flush extracted binary")?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o755))
            .with_context(|| format!("failed to set executable bit on {}", tmp_path.display()))?;
    }

    fs::rename(&tmp_path, deno_path).with_context(|| {
        format!(
            "failed to move binary from {} to {}",
            tmp_path.display(),
            deno_path.display()
        )
    })?;

    Ok(())
}

fn installed_deno_version(deno_path: &Path) -> Result<Option<String>> {
    if !deno_path.exists() {
        return Ok(None);
    }

    let output = Command::new(deno_path)
        .arg("--version")
        .output()
        .with_context(|| format!("failed to run {} --version", deno_path.display()))?;

    if !output.status.success() {
        return Ok(None);
    }

    let stdout = String::from_utf8(output.stdout).context("deno --version output was not UTF-8")?;
    let version = stdout
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .map(|value| format!("v{value}"));

    Ok(version)
}

fn delegate_to_deno(deno_path: &Path, args: Vec<OsString>) -> Result<RunOutcome> {
    let current_bin = deno_path
        .parent()
        .ok_or_else(|| anyhow!("deno binary path missing parent directory"))?;
    let mut command = Command::new(deno_path);
    command.args(args);
    prepend_path(&mut command, current_bin);

    let status = command
        .status()
        .with_context(|| format!("failed to execute {}", deno_path.display()))?;

    match status.code() {
        Some(code) => Ok(RunOutcome::Exit(code)),
        None => bail!("deno process terminated without an exit code"),
    }
}

fn prepend_path(command: &mut Command, prefix: &Path) {
    let mut entries = vec![prefix.to_path_buf()];
    if let Some(existing) = env::var_os("PATH") {
        entries.extend(env::split_paths(&existing));
    }
    if let Ok(joined) = env::join_paths(entries) {
        command.env("PATH", joined);
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn deno_target() -> Result<&'static str> {
    match (env::consts::OS, env::consts::ARCH) {
        ("linux", "x86_64") => Ok("x86_64-unknown-linux-gnu"),
        ("linux", "aarch64") => Ok("aarch64-unknown-linux-gnu"),
        ("macos", "x86_64") => Ok("x86_64-apple-darwin"),
        ("macos", "aarch64") => Ok("aarch64-apple-darwin"),
        (os, arch) => bail!(
            "unsupported platform {os}/{arch}; supported targets are linux/amd64, linux/arm64, macOS/amd64, and macOS/arm64"
        ),
    }
}

fn ensure_current_link(current_link: &Path, version_root: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        if let Some(parent) = current_link.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }

        if let Ok(existing) = fs::read_link(current_link) {
            if existing == version_root {
                return Ok(());
            }
        }

        if let Ok(metadata) = fs::symlink_metadata(current_link) {
            if metadata.file_type().is_dir() && !metadata.file_type().is_symlink() {
                fs::remove_dir_all(current_link).with_context(|| {
                    format!(
                        "failed to remove current link dir {}",
                        current_link.display()
                    )
                })?;
            } else {
                fs::remove_file(current_link).with_context(|| {
                    format!("failed to remove current link {}", current_link.display())
                })?;
            }
        }

        symlink(version_root, current_link).with_context(|| {
            format!(
                "failed to point {} at {}",
                current_link.display(),
                version_root.display()
            )
        })?;
        return Ok(());
    }

    #[allow(unreachable_code)]
    {
        let _ = (current_link, version_root);
        bail!("setup-deno current link management is only supported on unix targets")
    }
}

fn env_path(key: &str) -> Option<PathBuf> {
    env::var_os(key)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn env_value(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn env_bool(key: &str) -> Option<bool> {
    env_value(key).and_then(|value| match value.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    })
}

struct InstallLock {
    path: PathBuf,
}

impl InstallLock {
    fn acquire(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }

        let started = Instant::now();
        loop {
            match OpenOptions::new().write(true).create_new(true).open(path) {
                Ok(mut file) => {
                    writeln!(file, "pid={} acquired=true", process::id())
                        .context("failed to write install lock")?;
                    return Ok(Self {
                        path: path.to_path_buf(),
                    });
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                    if stale_lock(path)? {
                        fs::remove_file(path).with_context(|| {
                            format!("failed to clear stale lock {}", path.display())
                        })?;
                        continue;
                    }
                    if started.elapsed() >= LOCK_WAIT_TIMEOUT {
                        bail!("timed out waiting for install lock {}", path.display());
                    }
                    thread::sleep(LOCK_RETRY_DELAY);
                }
                Err(err) => {
                    return Err(err).with_context(|| {
                        format!("failed to create install lock {}", path.display())
                    })
                }
            }
        }
    }
}

impl Drop for InstallLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn stale_lock(path: &Path) -> Result<bool> {
    let modified = path
        .metadata()
        .with_context(|| format!("failed to stat lock {}", path.display()))?
        .modified()
        .with_context(|| format!("failed to read mtime for {}", path.display()))?;
    Ok(match SystemTime::now().duration_since(modified) {
        Ok(age) => age >= LOCK_STALE_AFTER,
        Err(_) => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_normalization_keeps_prefixed_versions() {
        assert_eq!(normalize_version("v2.7.12").unwrap(), "v2.7.12");
    }

    #[test]
    fn version_normalization_adds_prefix() {
        assert_eq!(normalize_version("2.7.12").unwrap(), "v2.7.12");
    }

    #[test]
    fn checksum_parser_supports_asset_filenames() {
        let text = "abc123  deno-aarch64-apple-darwin.zip\n";
        assert_eq!(
            parse_checksum_text(text, "deno-aarch64-apple-darwin.zip"),
            Some("abc123".to_string())
        );
    }

    #[test]
    fn checksum_parser_supports_hash_only_files() {
        let text = "abc123\n";
        assert_eq!(
            parse_checksum_text(text, "deno-aarch64-apple-darwin.zip"),
            Some("abc123".to_string())
        );
    }

    #[test]
    fn invocation_parser_strips_provider_flags() {
        let invocation = parse_invocation([
            OsString::from("setup-deno"),
            OsString::from("--setup-deno-install-only"),
            OsString::from("--version"),
        ]);
        assert!(invocation.install_only);
        assert_eq!(invocation.forwarded_args, vec![OsString::from("--version")]);
    }
}
