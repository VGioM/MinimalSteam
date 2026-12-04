//! Les versions de Proton : celles de Valve (installées par Steam, comme un jeu gratuit)
//! et les GE-Proton de GloriousEggroll (téléchargées depuis leurs releases GitHub, vérifiées,
//! puis rangées dans `compatibilitytools.d`, là où Steam et MinimalSteam les trouvent).

use crate::steam::{self, Account};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

/// (appid Steam, nom interne, nom affiché) des Proton de Valve, du plus conseillé au plus ancien.
pub const OFFICIAL: [(u32, &str, &str); 5] = [
    (1493710, "proton_experimental", "Proton Experimental"),
    (2180100, "proton_hotfix", "Proton Hotfix"),
    (4628710, "proton_11", "Proton 11.0"),
    (3658110, "proton_10", "Proton 10.0"),
    (2805730, "proton_9", "Proton 9.0"),
];
pub const EXPERIMENTAL: u32 = 1493710;
const GE_REPO: &str = "GloriousEggroll/proton-ge-custom";
pub const GE_PAGE: &str = "https://github.com/GloriousEggroll/proton-ge-custom";

/// Le dossier où Steam lit les Proton ajoutés à la main. Sans Steam, celui qu'il lirait une fois installé.
pub fn tools_dir(a: Option<&Account>) -> Option<PathBuf> {
    if let Some(a) = a { return Some(a.root.join("compatibilitytools.d")); }
    let root = steam::roots().into_iter().next()
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share/Steam")))?;
    Some(root.join("compatibilitytools.d"))
}

/// Un Proton de Valve est installé (présent dans une bibliothèque Steam).
pub fn official_installed(a: &Account, id: u32) -> bool {
    steam::libraries(&a.root).iter().any(|l| l.join(format!("steamapps/appmanifest_{id}.acf")).is_file())
}

/// Un Proton rangé dans `compatibilitytools.d`.
#[derive(Clone, Debug, PartialEq)]
pub struct Custom { pub dir: PathBuf, pub folder: String, pub internal: String, pub label: String }

impl Custom {
    pub fn is_ge(&self) -> bool { self.folder.starts_with("GE-Proton") }
}

pub fn customs(dir: &Path) -> Vec<Custom> {
    let Ok(list) = std::fs::read_dir(dir) else { return vec![] };
    let mut out: Vec<Custom> = list.flatten().filter_map(|d| {
        let path = d.path();
        let folder = d.file_name().to_str()?.to_string();
        if folder.starts_with('.') || !path.join("proton").is_file() { return None; }
        let kv = steam::read_kv(&path.join("compatibilitytool.vdf"))?;
        let (internal, v) = kv.path(&["compatibilitytools", "compat_tools"])?.entries().first()?;
        let label = v.str("display_name").unwrap_or(internal).to_string();
        Some(Custom { dir: path, folder, internal: internal.clone(), label })
    }).collect();
    out.sort_by(|a, b| natural(&b.folder).cmp(&natural(&a.folder)));
    out
}

/// Pour trier GE-Proton11-16 avant GE-Proton11-9.
fn natural(s: &str) -> Vec<(u64, String)> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut num = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() { if !cur.is_empty() { out.push((0, std::mem::take(&mut cur))); } num.push(c); }
        else { if !num.is_empty() { out.push((num.parse().unwrap_or(0) + 1, String::new())); num.clear(); } cur.push(c); }
    }
    if !num.is_empty() { out.push((num.parse().unwrap_or(0) + 1, String::new())); }
    if !cur.is_empty() { out.push((0, cur)); }
    out
}

// ---------------------------------------------------------------- GE-Proton sur GitHub

#[derive(Clone, Debug, PartialEq)]
pub struct GeRelease { pub tag: String, pub date: String, pub url: String, pub size: u64, pub digest: Option<String>, pub page: String }

#[derive(Deserialize)]
struct GhAsset { name: String, browser_download_url: String, size: u64, digest: Option<String> }
#[derive(Deserialize)]
struct GhRelease { tag_name: String, html_url: Option<String>, published_at: Option<String>, assets: Vec<GhAsset>, #[serde(default)] draft: bool, #[serde(default)] prerelease: bool }

fn agent(long: bool) -> ureq::Agent {
    let mut b = ureq::Agent::config_builder()
        .user_agent(concat!("MinimalSteam/", env!("CARGO_PKG_VERSION")))
        .timeout_connect(Some(std::time::Duration::from_secs(20)));
    // Une archive de 600 Mo peut prendre longtemps : pas de limite totale, seulement si plus rien n'arrive.
    b = if long { b.timeout_recv_body(None).timeout_recv_response(Some(std::time::Duration::from_secs(60))) } else { b.timeout_global(Some(std::time::Duration::from_secs(30))) };
    b.build().into()
}

/// L'archive pour PC (x86_64) d'une release : `GE-ProtonX-Y-x86_64.tar.gz`, ou `GE-ProtonX-Y.tar.gz` avant.
fn pick_asset(tag: &str, assets: &[GhAsset]) -> Option<usize> {
    assets.iter().position(|a| a.name == format!("{tag}-x86_64.tar.gz"))
        .or_else(|| assets.iter().position(|a| a.name == format!("{tag}.tar.gz")))
}

fn ge_from(rels: Vec<GhRelease>) -> Vec<GeRelease> {
    rels.into_iter().filter(|r| !r.draft && !r.prerelease && r.tag_name.starts_with("GE-Proton")).filter_map(|r| {
        let a = &r.assets[pick_asset(&r.tag_name, &r.assets)?];
        Some(GeRelease {
            tag: r.tag_name.clone(),
            date: r.published_at.as_deref().unwrap_or("").chars().take(10).collect(),
            url: a.browser_download_url.clone(),
            size: a.size,
            digest: a.digest.as_ref().and_then(|d| d.strip_prefix("sha256:")).map(str::to_lowercase),
            page: r.html_url.clone().unwrap_or_else(|| format!("{GE_PAGE}/releases")),
        })
    }).collect()
}

/// Les dernières GE-Proton publiées, la plus récente d'abord.
pub fn ge_releases() -> Result<Vec<GeRelease>, String> {
    let mut resp = agent(false).get(&format!("https://api.github.com/repos/{GE_REPO}/releases?per_page=8"))
        .header("Accept", "application/vnd.github+json")
        .call().map_err(|e| format!("GitHub n'a pas répondu ({e})."))?;
    let rels: Vec<GhRelease> = resp.body_mut().read_json().map_err(|_| "Réponse de GitHub illisible.".to_string())?;
    let out = ge_from(rels);
    if out.is_empty() { return Err("Aucune GE-Proton pour PC trouvée sur GitHub.".into()); }
    Ok(out)
}

/// Une GE-Proton est déjà là sous ce nom (`GE-Proton11-16` ou `GE-Proton11-16-x86_64`).
pub fn has_ge(installed: &[Custom], tag: &str) -> bool {
    installed.iter().any(|c| c.folder == tag || c.folder == format!("{tag}-x86_64") || c.internal == tag || c.internal == format!("{tag}-x86_64"))
}

/// Télécharge, vérifie et décompresse une GE-Proton dans `dir`. Renvoie le dossier créé.
pub fn install_ge(rel: &GeRelease, dir: &Path, progress: impl Fn(f32)) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Impossible de créer {} : {e}", dir.display()))?;
    let work = dir.join(format!(".minimalsteam-{}-{}", rel.tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let result = (|| -> Result<PathBuf, String> {
        let archive = work.join("archive.tar.gz");
        let resp = agent(true).get(&rel.url).call().map_err(|e| format!("Téléchargement impossible ({e})."))?;
        let mut reader = resp.into_body().into_with_config().limit(u64::MAX).reader();
        let mut out = std::fs::File::create(&archive).map_err(|e| e.to_string())?;
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 1 << 16];
        let mut done: u64 = 0;
        loop {
            let n = reader.read(&mut buf).map_err(|e| format!("Téléchargement interrompu ({e})."))?;
            if n == 0 { break; }
            hash.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(|e| format!("Écriture impossible ({e}) : le disque est peut-être plein."))?;
            done += n as u64;
            if rel.size > 0 { progress(done as f32 / rel.size as f32 * 0.9); }
        }
        drop(out);
        if rel.size > 0 && done != rel.size { return Err("Le fichier téléchargé est incomplet.".into()); }
        let hex: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if let Some(d) = &rel.digest { if &hex != d { return Err("L'empreinte du fichier ne correspond pas à celle publiée sur GitHub.".into()); } }
        progress(0.92);
        let unpack = work.join("contenu");
        std::fs::create_dir_all(&unpack).map_err(|e| e.to_string())?;
        let mut tar = steam::host_command("tar");
        tar.arg("-xzf").arg(&archive).arg("-C").arg(&unpack).stderr(std::process::Stdio::piped());
        let o = tar.output().map_err(|e| format!("Décompression impossible ({e})."))?;
        if !o.status.success() {
            let why = String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("").to_string();
            return Err(format!("Décompression impossible : {why}"));
        }
        let _ = std::fs::remove_file(&archive);
        // L'archive contient un seul dossier, avec `proton` dedans.
        let inner = std::fs::read_dir(&unpack).map_err(|e| e.to_string())?.flatten().map(|e| e.path())
            .find(|p| p.join("proton").is_file()).ok_or("L'archive ne contient pas de Proton.")?;
        let name = inner.file_name().ok_or("nom inconnu")?.to_owned();
        let target = dir.join(&name);
        if target.exists() { return Err(format!("{} est déjà installée.", name.to_string_lossy())); }
        std::fs::rename(&inner, &target).map_err(|e| e.to_string())?;
        progress(1.0);
        Ok(target)
    })();
    let _ = std::fs::remove_dir_all(&work);
    result
}

/// Supprime une version rangée dans `compatibilitytools.d` (et rien d'autre).
pub fn remove(dir: &Path, c: &Custom) -> Result<(), String> {
    let parent = c.dir.parent().and_then(|p| p.canonicalize().ok());
    if parent.is_none() || parent != dir.canonicalize().ok() || !c.dir.join("proton").is_file() {
        return Err("Ce dossier n'est pas une version de Proton ajoutée.".into());
    }
    std::fs::remove_dir_all(&c.dir).map_err(|e| format!("Suppression impossible : {e}"))
}

pub fn size_text(n: u64) -> String { format!("{} Mo", n / 1_000_000) }

// ---------------------------------------------------------------- tâches de fond

pub enum Ev {
    Releases(Result<Vec<GeRelease>, String>),
    Progress(String, f32),
    Installed(String, Result<PathBuf, String>),
}

/// L'état des GE-Proton : liste publiée et téléchargement en cours (un seul à la fois).
pub struct Manager {
    tx: mpsc::Sender<Ev>,
    rx: mpsc::Receiver<Ev>,
    pub releases: Option<Result<Vec<GeRelease>, String>>,
    pub loading: bool,
    /// (tag, avancement 0..1) du téléchargement en cours.
    pub job: Option<(String, f32)>,
    /// Le nom de la dernière installée : à proposer dans la fenêtre « Aucun Proton ».
    pub last_installed: Option<String>,
    /// Confirmation de suppression : (dossier, instant du premier clic).
    pub remove_confirm: Option<(String, std::time::Instant)>,
    /// Vérification au démarrage faite, nouvelle version signalée.
    pub auto_done: bool,
    /// Proton Experimental demandé à Steam depuis la fenêtre « Aucun Proton ».
    pub valve_asked: bool,
    pub told: bool,
    /// Les versions rangées dans `compatibilitytools.d`, relues toutes les 2 s au plus.
    cache: Option<(std::time::Instant, PathBuf, Vec<Custom>)>,
}

impl Manager {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Manager { tx, rx, releases: None, loading: false, job: None, last_installed: None, remove_confirm: None, auto_done: false, valve_asked: false, told: false, cache: None }
    }

    pub fn refresh(&mut self, ctx: &eframe::egui::Context) {
        if self.loading { return; }
        self.loading = true;
        let (tx, c) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || { let _ = tx.send(Ev::Releases(ge_releases())); c.request_repaint(); });
    }

    pub fn install(&mut self, ctx: &eframe::egui::Context, rel: GeRelease, dir: PathBuf) {
        if self.job.is_some() { return; }
        self.job = Some((rel.tag.clone(), 0.0));
        let (tx, c) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let last = std::cell::Cell::new(-1i32);
            let r = install_ge(&rel, &dir, |p| {
                // Une mise à jour de l'écran par pour cent, pas à chaque bloc lu.
                let pc = (p * 100.0) as i32;
                if pc != last.get() { last.set(pc); let _ = tx.send(Ev::Progress(rel.tag.clone(), p)); c.request_repaint(); }
            });
            let _ = tx.send(Ev::Installed(rel.tag.clone(), r));
            c.request_repaint();
        });
    }

    /// À appeler à chaque image. Renvoie les installations terminées (tag, résultat).
    pub fn poll(&mut self) -> Vec<(String, Result<PathBuf, String>)> {
        let mut done = vec![];
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                Ev::Releases(r) => { self.loading = false; self.releases = Some(r); }
                Ev::Progress(tag, p) => { if self.job.as_ref().is_some_and(|j| j.0 == tag) { self.job = Some((tag, p)); } }
                Ev::Installed(tag, r) => {
                    self.job = None;
                    self.cache = None;
                    if r.is_ok() { self.last_installed = Some(tag.clone()); }
                    done.push((tag, r));
                }
            }
        }
        done
    }

    pub fn installed(&mut self, dir: &Path) -> Vec<Custom> {
        let fresh = self.cache.as_ref().is_some_and(|(t, d, _)| d == dir && t.elapsed().as_secs() < 2);
        if !fresh { self.cache = Some((std::time::Instant::now(), dir.to_path_buf(), customs(dir))); }
        self.cache.as_ref().map(|c| c.2.clone()).unwrap_or_default()
    }

    /// À relire tout de suite (après une installation ou une suppression).
    pub fn forget(&mut self) { self.cache = None; }

    /// La dernière GE-Proton publiée, si elle n'est pas installée alors qu'une plus ancienne l'est.
    pub fn newer_than_installed(&self, installed: &[Custom]) -> Option<&GeRelease> {
        let newest = self.releases.as_ref()?.as_ref().ok()?.first()?;
        (installed.iter().any(Custom::is_ge) && !has_ge(installed, &newest.tag)).then_some(newest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str) -> GhAsset { GhAsset { name: name.into(), browser_download_url: format!("https://x/{name}"), size: 10, digest: Some("sha256:AB".into()) } }

    #[test]
    fn picks_the_pc_archive() {
        let rels = vec![
            GhRelease { tag_name: "GE-Proton11-16".into(), html_url: None, published_at: Some("2026-12-01T01:15:25Z".into()), draft: false, prerelease: false,
                assets: vec![asset("GE-Proton11-16-aarch64.tar.gz"), asset("GE-Proton11-16-x86_64.sha512sum"), asset("GE-Proton11-16-x86_64.tar.gz")] },
            GhRelease { tag_name: "GE-Proton10-34".into(), html_url: None, published_at: None, draft: false, prerelease: false,
                assets: vec![asset("GE-Proton10-34.sha512sum"), asset("GE-Proton10-34.tar.gz")] },
            GhRelease { tag_name: "GE-Proton9-1".into(), html_url: None, published_at: None, draft: true, prerelease: false, assets: vec![asset("GE-Proton9-1.tar.gz")] },
        ];
        let ge = ge_from(rels);
        assert_eq!(ge.len(), 2);
        assert!(ge[0].url.ends_with("GE-Proton11-16-x86_64.tar.gz"));
        assert_eq!(ge[0].date, "2026-12-01");
        assert_eq!(ge[0].digest.as_deref(), Some("ab"));
        assert!(ge[1].url.ends_with("GE-Proton10-34.tar.gz"));
    }

    #[test]
    fn natural_order_and_presence() {
        let d = std::env::temp_dir().join(format!("ms-proton-{}", std::process::id()));
        for (f, internal) in [("GE-Proton11-9-x86_64", "GE-Proton11-9-x86_64"), ("GE-Proton11-16-x86_64", "GE-Proton11-16-x86_64"), ("GE-Proton10-34", "GE-Proton10-34")] {
            std::fs::create_dir_all(d.join(f)).unwrap();
            std::fs::write(d.join(f).join("proton"), "").unwrap();
            std::fs::write(d.join(f).join("compatibilitytool.vdf"), format!("\"compatibilitytools\"\n{{\n\"compat_tools\"\n{{\n\"{internal}\"\n{{\n\"install_path\" \".\"\n\"display_name\" \"{internal}\"\n}}\n}}\n}}\n")).unwrap();
        }
        std::fs::create_dir_all(d.join(".minimalsteam-x")).unwrap();
        let c = customs(&d);
        assert_eq!(c.iter().map(|c| c.folder.as_str()).collect::<Vec<_>>(), ["GE-Proton11-16-x86_64", "GE-Proton11-9-x86_64", "GE-Proton10-34"]);
        assert!(has_ge(&c, "GE-Proton11-16") && has_ge(&c, "GE-Proton10-34") && !has_ge(&c, "GE-Proton11-15"));
        assert!(remove(&d, &c[1]).is_ok());
        assert!(!d.join("GE-Proton11-9-x86_64").exists());
        let outside = Custom { dir: std::env::temp_dir(), folder: "x".into(), internal: "x".into(), label: "x".into() };
        assert!(remove(&d, &outside).is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }
}

#[cfg(test)]
mod real {
    /// Vraie installation de la dernière GE-Proton (≈ 600 Mo) : `cargo test -- --ignored real_ge_install`.
    #[test]
    #[ignore]
    fn real_ge_install() {
        let d = std::env::var("MS_GE_DIR").map(std::path::PathBuf::from).unwrap_or_else(|_| std::env::temp_dir().join("ms-ge-real"));
        let rel = super::ge_releases().unwrap().remove(0);
        let dir = super::install_ge(&rel, &d, |_| {}).unwrap();
        assert!(dir.join("proton").is_file());
        let c = super::customs(&d);
        assert!(super::has_ge(&c, &rel.tag));
        assert!(std::fs::read_dir(&d).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with(".minimalsteam")));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
