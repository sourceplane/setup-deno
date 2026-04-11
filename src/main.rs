use std::fs::{self, File};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{anyhow, bail, Context, Result};
use clap::Parser;
use reqwest::blocking::Client;
use sha2::{Digest, Sha256};
use zip::ZipArchive;

const GITHUB_RELEASE_BASE: &str = "https://github.com/denoland/deno/releases/download";

#[derive(Debug, Clone, Parser)]
#[command(
    name = "setup-deno",
    about = "Install Deno into a tinx-managed runtime bin directory"
)]
struct Args {
    /// Deno version to install (example: v2.4.0, latest)
    #[arg(long, env = "DENO_VERSION", default_value = "latest")]
    version: String,

    /// Managed bin directory where deno should be installed.
    #[arg(long, env = "TINX_BIN_DIR", default_value = ".tinx/bin")]
    bin_dir: PathBuf,

    /// If true, fail when checksum material cannot be downloaded.
    #[arg(long, env = "TINX_STRICT_CHECKSUM", default_value_t = false)]
    strict_checksum: bool,
}

fn main() -> Result<()> {
    let args = Args::parse();
    run(args)
}

fn run(args: Args) -> Result<()> {
    let target = deno_target()?;
    let desired_version = resolve_version(&args.version)?;

    fs::create_dir_all(&args.bin_dir)
        .with_context(|| format!("failed to create bin dir {}", args.bin_dir.display()))?;

    let deno_path = args.bin_dir.join("deno");

    if let Some(installed) = installed_deno_version(&deno_path)? {
        if installed == desired_version {
            println!(
                "[setup-deno] deno {} already installed at {}, skipping",
                installed,
                deno_path.display()
            );
            return Ok(());
        }
        println!(
            "[setup-deno] found deno {}, upgrading to {}",
            installed, desired_version
        );
    }

    let client = Client::builder()
        .user_agent("tinx-provider-setup-deno/0.1.0")
        .build()
        .context("failed to create HTTP client")?;

    let archive_name = format!("deno-{}.zip", target);
    let archive_url = format!(
        "{}/{}/{}",
        GITHUB_RELEASE_BASE, desired_version, archive_name
    );
    println!("[setup-deno] downloading {}", archive_url);
    let zip_bytes = download_bytes(&client, &archive_url)
        .with_context(|| format!("failed to download deno archive from {archive_url}"))?;

    let archive_hash = sha256_hex(&zip_bytes);
    if let Err(err) = verify_checksum(&client, &desired_version, &archive_name, &archive_hash) {
        if args.strict_checksum {
            return Err(err);
        }
        eprintln!("[setup-deno] warning: {err:#}");
    }

    install_zip_binary(&zip_bytes, &deno_path)
        .with_context(|| format!("failed to install deno to {}", deno_path.display()))?;

    println!(
        "[setup-deno] installed deno {} to {}",
        desired_version,
        deno_path.display()
    );
    println!(
        "[setup-deno] ensure tinx runtime PATH includes {}",
        args.bin_dir.display()
    );

    Ok(())
}

fn resolve_version(input: &str) -> Result<String> {
    if input == "latest" {
        Ok(fetch_latest_version()?)
    } else if input.starts_with('v') {
        Ok(input.to_owned())
    } else {
        Ok(format!("v{}", input))
    }
}

fn fetch_latest_version() -> Result<String> {
    let client = Client::builder()
        .user_agent("tinx-provider-setup-deno/0.1.0")
        .build()
        .context("failed to create HTTP client")?;

    let redirect_target = client
        .get("https://github.com/denoland/deno/releases/latest")
        .send()
        .context("failed to resolve latest deno release")?
        .url()
        .to_string();

    let version = redirect_target
        .rsplit('/')
        .next()
        .ok_or_else(|| anyhow!("could not parse latest version from redirect URL"))?;

    if !version.starts_with('v') {
        bail!("latest release value did not look like semver tag: {version}");
    }

    Ok(version.to_string())
}

fn deno_target() -> Result<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Ok("x86_64-unknown-linux-gnu"),
        ("linux", "aarch64") => Ok("aarch64-unknown-linux-gnu"),
        ("macos", "x86_64") => Ok("x86_64-apple-darwin"),
        ("macos", "aarch64") => Ok("aarch64-apple-darwin"),
        (os, arch) => bail!(
            "unsupported platform {os}/{arch}; this provider currently supports linux/amd64, linux/arm64, macOS/amd64, and macOS/arm64"
        ),
    }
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

fn verify_checksum(
    client: &Client,
    version: &str,
    archive_name: &str,
    archive_hash: &str,
) -> Result<()> {
    let sums_url = format!("{}/{}/SHASUMS256.txt", GITHUB_RELEASE_BASE, version);
    println!("[setup-deno] downloading checksum {}", sums_url);
    let sums = download_bytes(client, &sums_url)
        .with_context(|| format!("unable to fetch SHASUMS256.txt at {sums_url}"))?;
    let sums_text = String::from_utf8(sums).context("SHASUMS256.txt is not valid UTF-8")?;

    let expected = expected_hash_for(&sums_text, archive_name)
        .ok_or_else(|| anyhow!("no checksum entry for {archive_name} in SHASUMS256.txt"))?;

    if expected != archive_hash {
        bail!("checksum mismatch for {archive_name}: expected {expected}, got {archive_hash}");
    }

    println!("[setup-deno] checksum verified for {}", archive_name);
    Ok(())
}

fn expected_hash_for(sums_text: &str, filename: &str) -> Option<String> {
    sums_text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?;
        (name == filename).then(|| hash.to_string())
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn install_zip_binary(zip_bytes: &[u8], deno_path: &Path) -> Result<()> {
    let reader = Cursor::new(zip_bytes);
    let mut zip = ZipArchive::new(reader).context("archive is not a valid zip")?;

    let mut deno_entry = zip
        .by_name("deno")
        .or_else(|_| zip.by_name("deno.exe"))
        .context("zip archive does not contain deno binary")?;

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
        .map(|v| format!("v{v}"));

    Ok(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_lookup_finds_match() {
        let sums =
            "abc123 deno-x86_64-unknown-linux-gnu.zip\ndef456 deno-aarch64-unknown-linux-gnu.zip\n";
        assert_eq!(
            expected_hash_for(sums, "deno-aarch64-unknown-linux-gnu.zip"),
            Some("def456".into())
        );
    }

    #[test]
    fn checksum_lookup_returns_none() {
        let sums = "abc123 deno-x86_64-unknown-linux-gnu.zip\n";
        assert_eq!(expected_hash_for(sums, "unknown.zip"), None);
    }

    #[test]
    fn version_normalization_works() {
        assert_eq!(resolve_version("v2.4.0").unwrap(), "v2.4.0");
        assert_eq!(resolve_version("2.4.0").unwrap(), "v2.4.0");
    }
}
