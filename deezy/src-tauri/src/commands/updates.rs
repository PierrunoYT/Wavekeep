use super::*;
use semver::Version;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tauri_plugin_updater::{Update, UpdaterExt};
use tokio::sync::Mutex;

const RELEASES: &str = "https://github.com/PierrunoYT/Wavekeep/releases/latest";
const API: &str = "https://api.github.com/repos/PierrunoYT/Wavekeep/releases/latest";
const CHECK_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
}

impl Release {
    fn newer_than(&self, installed: &Version) -> Result<Option<Version>, String> {
        let tag = self.tag_name.strip_prefix('v').unwrap_or(&self.tag_name);
        let version = Version::parse(tag).map_err(|_| "Invalid release version")?;
        Ok((!self.draft && !self.prerelease && version.pre.is_empty()
            && version.cmp_precedence(installed).is_gt()).then_some(version))
    }

    fn includes(&self, url: &Url) -> bool {
        url.scheme() == "https" && url.host_str() == Some("github.com")
            && url.path().starts_with(&format!("/PierrunoYT/Wavekeep/releases/download/{}/", self.tag_name))
            && self.assets.iter().any(|a| a.browser_download_url == url.as_str()
                && (1..=512 * 1024 * 1024).contains(&a.size))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    version: String,
    can_install: bool,
}

struct Pending {
    update: Update,
    bytes: Option<Vec<u8>>,
}

/// The WebView never supplies an endpoint, signature, installer or executable path.
#[derive(Default)]
pub struct AppUpdater(Mutex<Option<Pending>>);

pub fn signing_configured(app: &AppHandle) -> bool {
    app.config().plugins.0.get("updater")
        .and_then(|config| config["pubkey"].as_str())
        .is_some_and(|key| !key.trim().is_empty())
}

async fn latest_release() -> Result<Release, String> {
    let response = reqwest::Client::builder()
        .https_only(true)
        .user_agent(concat!("Wavekeep/", env!("CARGO_PKG_VERSION")))
        .timeout(CHECK_TIMEOUT)
        .build().map_err(|_| "Update client unavailable")?
        .get(API).send().await.and_then(reqwest::Response::error_for_status)
        .map_err(|_| "Cannot check GitHub releases")?;
    let body = crate::audio::read_capped(response, 2 * 1024 * 1024, "Release metadata").await?;
    serde_json::from_slice(&body).map_err(|_| "Invalid GitHub release".into())
}

#[tauri::command]
pub async fn check_for_update(app: AppHandle, updater: tauri::State<'_, AppUpdater>) -> Result<Option<UpdateInfo>, String> {
    let mut pending = updater.0.try_lock().map_err(|_| "Updater busy")?;
    *pending = None;
    let release = latest_release().await?;
    let Some(version) = release.newer_than(&app.package_info().version)? else {
        return Ok(None);
    };
    let version = version.to_string();
    // Source builds, package-manager installs and releases without a signed
    // manifest can still use the official release page. Never run their assets.
    #[cfg(target_os = "linux")]
    let supported = app.env().appimage.is_some();
    #[cfg(not(target_os = "linux"))]
    let supported = true;
    if supported && signing_configured(&app)
        && release.assets.iter().any(|a| a.name == "latest.json" && a.size <= 1024 * 1024)
    {
        let endpoint = Url::parse(&format!(
            "https://github.com/PierrunoYT/Wavekeep/releases/download/{}/latest.json", release.tag_name
        )).map_err(|_| "Invalid release tag")?;
        let client = app.updater_builder()
            .endpoints(vec![endpoint]).map_err(|_| "Invalid update endpoint")?
            .timeout(Duration::from_secs(600))
            .build().map_err(|_| "Updater unavailable")?;
        let checked = tokio::time::timeout(CHECK_TIMEOUT, client.check()).await
            .map_err(|_| "Manifest check timed out")?;
        if let Ok(Some(update)) = checked {
            if update.version != version || !release.includes(&update.download_url) {
                return Err("Update does not match the release".into());
            }
            *pending = Some(Pending { update, bytes: None });
        }
    }
    Ok(Some(UpdateInfo { version, can_install: pending.is_some() }))
}

#[tauri::command]
pub async fn download_update(version: String, updater: tauri::State<'_, AppUpdater>) -> Result<(), String> {
    let mut pending = updater.0.try_lock().map_err(|_| "Updater busy")?;
    let item = pending.as_mut().filter(|p| p.update.version == version).ok_or("Check again")?;
    if item.bytes.is_none() {
        // Tauri verifies the entire package with the build's pinned public key.
        let bytes = item.update.download(|_, _| {}, || {}).await
            .map_err(|_| "Update download or verification failed")?;
        item.bytes = Some(bytes);
    }
    Ok(())
}

#[tauri::command]
pub async fn install_update(
    version: String,
    updater: tauri::State<'_, AppUpdater>,
    state: tauri::State<'_, AppState>,
    app: AppHandle,
) -> Result<(), String> {
    let mut pending = updater.0.try_lock().map_err(|_| "Updater busy")?;
    // Hold the same lock used for download admission through installer handoff.
    let active = state.download_cancellations.lock().await;
    if is_shutting_down() || !active.is_empty() {
        return Err("Downloads active or closing".into());
    }
    let item = pending.take().filter(|p| p.update.version == version).ok_or("Check again")?;
    let bytes = item.bytes.ok_or("Download the update first")?;
    run_blocking(move || item.update.install(bytes).map_err(|_| "Installation failed".to_string())).await?;
    // Windows exits in install(); AppImage and macOS need an explicit restart.
    begin_shutdown();
    drop(active);
    app.restart()
}

#[tauri::command]
pub async fn open_update_page() -> Result<(), String> {
    run_blocking(|| open::that(RELEASES).map_err(|_| "Cannot open releases".to_string())).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str) -> Release {
        Release { tag_name: tag.into(), draft: false, prerelease: false, assets: vec![] }
    }

    #[test]
    fn only_newer_stable_releases_are_offered() {
        let current = Version::new(0, 9, 0);
        assert_eq!(release("v0.10.0").newer_than(&current).unwrap(), Some(Version::new(0, 10, 0)));
        for tag in ["0.9.0", "v0.8.9", "v0.9.0+build", "v1.0.0-beta.1"] {
            assert_eq!(release(tag).newer_than(&current).unwrap(), None);
        }
        let mut candidate = release("v1.0.0");
        candidate.prerelease = true;
        assert!(candidate.newer_than(&current).unwrap().is_none());
        candidate.prerelease = false;
        candidate.draft = true;
        assert!(candidate.newer_than(&current).unwrap().is_none());
        assert!(release("v1.0.0/other").newer_than(&current).is_err());
    }

    #[test]
    fn installer_must_belong_to_the_checked_release() {
        let mut candidate = release("v1.0.0");
        let url = Url::parse("https://github.com/PierrunoYT/Wavekeep/releases/download/v1.0.0/setup.exe").unwrap();
        assert!(!candidate.includes(&url));
        candidate.assets.push(Asset { name: "setup.exe".into(), browser_download_url: url.to_string(), size: 100 });
        assert!(candidate.includes(&url));
        candidate.tag_name = "v2.0.0".into();
        assert!(!candidate.includes(&url));
    }
}
