//! Les versions de Proton : celles de Valve (installées par Steam, comme un jeu gratuit),
//! UMU-Proton (le Proton de Valve recompilé par umu-launcher, sans Steam) et les GE-Proton de
//! GloriousEggroll. Les deux dernières sont téléchargées depuis leurs releases GitHub, vérifiées,
//! puis rangées dans `compatibilitytools.d`, là où Steam et MinimalSteam les trouvent.

use crate::steam::{self, Account};
use serde::Deserialize;
use sha2::{Digest, Sha256, Sha512};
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

/// Les Proton publiés sur GitHub.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family { Umu, Ge }

impl Family {
    pub const ALL: [Family; 2] = [Family::Umu, Family::Ge];
    fn repo(self) -> &'static str { match self { Family::Umu => "Open-Wine-Components/umu-proton", Family::Ge => "GloriousEggroll/proton-ge-custom" } }
    pub fn prefix(self) -> &'static str { match self { Family::Umu => "UMU-Proton", Family::Ge => "GE-Proton" } }
    pub fn page(self) -> String { format!("https://github.com/{}", self.repo()) }
    pub fn index(self) -> usize { self as usize }
    pub fn of(name: &str) -> Option<Family> { Family::ALL.into_iter().find(|f| name.starts_with(f.prefix())) }
}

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
    pub fn family(&self) -> Option<Family> { Family::of(&self.folder) }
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
pub struct Release { pub family: Family, pub tag: String, pub date: String, pub url: String, pub size: u64, pub digest: Option<String>, pub sha512: Option<String>, pub page: String }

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

/// Un fichier pour PC (x86_64) d'une release : `<tag>-x86_64.<ext>`, ou `<tag>.<ext>` avant.
fn pick_asset(tag: &str, ext: &str, assets: &[GhAsset]) -> Option<usize> {
    assets.iter().position(|a| a.name == format!("{tag}-x86_64.{ext}"))
        .or_else(|| assets.iter().position(|a| a.name == format!("{tag}.{ext}")))
}

fn releases_from(family: Family, rels: Vec<GhRelease>) -> Vec<Release> {
    rels.into_iter().filter(|r| !r.draft && !r.prerelease && r.tag_name.starts_with(family.prefix())).filter_map(|r| {
        let a = &r.assets[pick_asset(&r.tag_name, "tar.gz", &r.assets)?];
        let sha512 = pick_asset(&r.tag_name, "sha512sum", &r.assets).map(|i| r.assets[i].browser_download_url.clone());
        Some(Release {
            family,
            sha512,
            tag: r.tag_name.clone(),
            date: r.published_at.as_deref().unwrap_or("").chars().take(10).collect(),
            url: a.browser_download_url.clone(),
            size: a.size,
            digest: a.digest.as_ref().and_then(|d| d.strip_prefix("sha256:")).map(str::to_lowercase),
            page: r.html_url.clone().unwrap_or_else(|| format!("{}/releases", family.page())),
        })
    }).collect()
}

/// Les dernières versions publiées, la plus récente d'abord.
pub fn releases(family: Family) -> Result<Vec<Release>, String> {
    let mut resp = agent(false).get(&format!("https://api.github.com/repos/{}/releases?per_page=8", family.repo()))
        .header("Accept", "application/vnd.github+json")
        .call().map_err(|e| format!("GitHub n'a pas répondu ({e})."))?;
    let rels: Vec<GhRelease> = resp.body_mut().read_json().map_err(|_| "Réponse de GitHub illisible.".to_string())?;
    let out = releases_from(family, rels);
    if out.is_empty() { return Err(format!("Aucune {} pour PC trouvée sur GitHub.", family.prefix())); }
    Ok(out)
}

/// Une version est déjà là sous ce nom (`GE-Proton11-16` ou `GE-Proton11-16-x86_64`).
pub fn has_ge(installed: &[Custom], tag: &str) -> bool {
    installed.iter().any(|c| c.folder == tag || c.folder == format!("{tag}-x86_64") || c.internal == tag || c.internal == format!("{tag}-x86_64"))
}

/// L'empreinte SHA-512 publiée à côté de l'archive (`<empreinte>  <fichier>`).
fn published_sha512(url: &str) -> Result<String, String> {
    let text = agent(false).get(url).call().map_err(|e| format!("Empreinte introuvable ({e})."))?
        .body_mut().read_to_string().map_err(|e| format!("Empreinte illisible ({e})."))?;
    let hex = text.split_whitespace().next().unwrap_or("").to_lowercase();
    if hex.len() != 128 || !hex.chars().all(|c| c.is_ascii_hexdigit()) { return Err("Empreinte publiée illisible.".into()); }
    Ok(hex)
}

fn hex(b: &[u8]) -> String { b.iter().map(|b| format!("{b:02x}")).collect() }

/// Télécharge, vérifie et décompresse une version dans `dir`. Renvoie le dossier créé.
pub fn install_release(rel: &Release, dir: &Path, progress: impl Fn(f32)) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Impossible de créer {} : {e}", dir.display()))?;
    let work = dir.join(format!(".minimalsteam-{}-{}", rel.tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let result = (|| -> Result<PathBuf, String> {
        let archive = work.join("archive.tar.gz");
        // Sans empreinte publiée par GitHub (anciennes versions), celle du fichier .sha512sum.
        let want512 = match (&rel.digest, &rel.sha512) {
            (Some(_), _) => None,
            (None, Some(u)) => Some(published_sha512(u)?),
            (None, None) => return Err("Pas d'empreinte publiée pour cette version : installation refusée.".into()),
        };
        let resp = agent(true).get(&rel.url).call().map_err(|e| format!("Téléchargement impossible ({e})."))?;
        let mut reader = resp.into_body().into_with_config().limit(u64::MAX).reader();
        let mut out = std::fs::File::create(&archive).map_err(|e| e.to_string())?;
        let mut hash = Sha256::new();
        let mut hash512 = Sha512::new();
        let mut buf = vec![0u8; 1 << 16];
        let mut done: u64 = 0;
        loop {
            let n = reader.read(&mut buf).map_err(|e| format!("Téléchargement interrompu ({e})."))?;
            if n == 0 { break; }
            hash.update(&buf[..n]);
            if want512.is_some() { hash512.update(&buf[..n]); }
            out.write_all(&buf[..n]).map_err(|e| format!("Écriture impossible ({e}) : le disque est peut-être plein."))?;
            done += n as u64;
            if rel.size > 0 { progress(done as f32 / rel.size as f32 * 0.9); }
        }
        drop(out);
        if rel.size > 0 && done != rel.size { return Err("Le fichier téléchargé est incomplet.".into()); }
        let bad = "L'empreinte du fichier ne correspond pas à celle publiée sur GitHub.";
        if let Some(d) = &rel.digest { if &hex(&hash.finalize()) != d { return Err(bad.into()); } }
        if let Some(w) = &want512 { if &hex(&hash512.finalize()) != w { return Err(bad.into()); } }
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
    Releases(Family, Result<Vec<Release>, String>),
    Progress(String, f32),
    Installed(String, Result<PathBuf, String>),
}

/// L'état des UMU-Proton et GE-Proton : listes publiées et téléchargement en cours (un seul à la fois).
pub struct Manager {
    tx: mpsc::Sender<Ev>,
    rx: mpsc::Receiver<Ev>,
    /// Par famille (`Family::index`).
    pub releases: [Option<Result<Vec<Release>, String>>; 2],
    pub loading: [bool; 2],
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
        Manager { tx, rx, releases: [None, None], loading: [false, false], job: None, last_installed: None, remove_confirm: None, auto_done: false, valve_asked: false, told: false, cache: None }
    }

    pub fn refresh(&mut self, ctx: &eframe::egui::Context, family: Family) {
        if self.loading[family.index()] { return; }
        self.loading[family.index()] = true;
        let (tx, c) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || { let _ = tx.send(Ev::Releases(family, releases(family))); c.request_repaint(); });
    }

    pub fn list(&self, family: Family) -> Option<&Result<Vec<Release>, String>> { self.releases[family.index()].as_ref() }

    pub fn newest(&self, family: Family) -> Option<&Release> { self.list(family)?.as_ref().ok()?.first() }

    pub fn install(&mut self, ctx: &eframe::egui::Context, rel: Release, dir: PathBuf) {
        if self.job.is_some() { return; }
        self.job = Some((rel.tag.clone(), 0.0));
        let (tx, c) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let last = std::cell::Cell::new(-1i32);
            let r = install_release(&rel, &dir, |p| {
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
                Ev::Releases(f, r) => { self.loading[f.index()] = false; self.releases[f.index()] = Some(r); }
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

    /// La dernière version publiée d'une famille, si elle n'est pas installée alors qu'une plus ancienne l'est.
    pub fn newer_than_installed(&self, family: Family, installed: &[Custom]) -> Option<&Release> {
        let newest = self.newest(family)?;
        (installed.iter().any(|c| c.family() == Some(family)) && !has_ge(installed, &newest.tag)).then_some(newest)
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
        let ge = releases_from(Family::Ge, rels);
        assert_eq!(ge.len(), 2);
        assert!(ge[0].url.ends_with("GE-Proton11-16-x86_64.tar.gz"));
        assert_eq!(ge[0].date, "2026-12-01");
        assert_eq!(ge[0].digest.as_deref(), Some("ab"));
        assert!(ge[1].url.ends_with("GE-Proton10-34.tar.gz"));
        assert!(ge[0].sha512.as_deref().unwrap().ends_with("GE-Proton11-16-x86_64.sha512sum"));
        assert!(ge[1].sha512.as_deref().unwrap().ends_with("GE-Proton10-34.sha512sum"));
        let umu = vec![GhRelease { tag_name: "UMU-Proton-11.0-2e".into(), html_url: None, published_at: None, draft: false, prerelease: false,
            assets: vec![asset("UMU-Proton-11.0-2e-x86_64.tar.gz"), asset("UMU-Proton-11.0-2e-x86_64.sha512sum")] }];
        assert!(releases_from(Family::Ge, umu.iter().map(|r| GhRelease { tag_name: r.tag_name.clone(), html_url: None, published_at: None, draft: false, prerelease: false, assets: vec![asset("UMU-Proton-11.0-2e-x86_64.tar.gz")] }).collect()).is_empty());
        let u = releases_from(Family::Umu, umu);
        assert_eq!((u.len(), u[0].family), (1, Family::Umu));
        assert_eq!(Family::of("UMU-Proton-11.0-2e"), Some(Family::Umu));
        assert_eq!(Family::of("GE-Proton10-34"), Some(Family::Ge));
        assert_eq!(Family::of("Proton-tkg"), None);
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
        let fam = if std::env::var("MS_FAMILY").as_deref() == Ok("umu") { super::Family::Umu } else { super::Family::Ge };
        let mut list = super::releases(fam).unwrap();
        // MS_OLD=1 : une ancienne version, vérifiée par son fichier .sha512sum.
        let rel = if std::env::var("MS_OLD").is_ok() { list.into_iter().find(|r| r.digest.is_none()).unwrap() } else { list.remove(0) };
        let dir = super::install_release(&rel, &d, |_| {}).unwrap();
        assert!(dir.join("proton").is_file());
        let c = super::customs(&d);
        assert!(super::has_ge(&c, &rel.tag));
        assert!(std::fs::read_dir(&d).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with(".minimalsteam")));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
