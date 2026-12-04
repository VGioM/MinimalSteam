//! Réglages > Proton, et la fenêtre « Aucun Proton installé » au lancement d'un jeu Windows.

use super::*;
use proton::{Custom, GeRelease};

const CONFIRM: Duration = Duration::from_secs(4);

impl App {
    fn tools_folder(&self) -> Option<PathBuf> { proton::tools_dir(self.acc()) }

    /// Les jeux réglés sur cette version (menu Compatibilité).
    fn games_using(&self, c: &Custom) -> Vec<String> {
        let mut v: Vec<String> = self.games.iter().filter(|g| g.compat.as_deref() == Some(c.internal.as_str())).map(|g| g.name.clone()).collect();
        v.sort();
        v
    }

    fn refresh_tools(&mut self) {
        self.proton.forget();
        if let Some(a) = self.acc() { self.tools = steam::compat_tools(a); }
    }

    /// À chaque image : téléchargements terminés, nouvelle GE-Proton à signaler.
    pub(crate) fn proton_poll(&mut self, ctx: &egui::Context) {
        let test = self.hook.path.is_some();
        // Au démarrage, seulement si une GE-Proton est déjà là : savoir s'il en sort une nouvelle.
        if !self.proton.auto_done && !test && self.loaded {
            self.proton.auto_done = true;
            if let Some(dir) = self.tools_folder() {
                if self.proton.installed(&dir).iter().any(Custom::is_ge) { self.proton.refresh(ctx); }
            }
        }
        for (tag, r) in self.proton.poll() {
            match r {
                Ok(_) => {
                    self.refresh_tools();
                    let more = if self.steam_on { " Steam la verra après son prochain redémarrage." } else { "" };
                    self.set_status(format!("{tag} est installée : choisis-la dans Compatibilité.{more}"), false);
                }
                Err(e) => self.set_status(format!("{tag} : {e}"), true),
            }
        }
        if !self.proton.told && !test {
            if let Some(dir) = self.tools_folder() {
                let installed = self.proton.installed(&dir);
                if let Some(r) = self.proton.newer_than_installed(&installed) {
                    let tag = r.tag.clone();
                    self.proton.told = true;
                    self.set_status(format!("Nouvelle version : {tag}. Installe-la dans Réglages > Proton."), false);
                }
            }
        }
        // Fenêtre « Aucun Proton » ouverte : un Proton de Valve installé par Steam apparaît tout seul.
        if self.no_proton.is_some() && self.tools.is_empty() && self.proton.job.is_none() {
            if let Some(a) = self.acc() {
                if proton::OFFICIAL.iter().any(|t| proton::official_installed(a, t.0)) { self.refresh_tools(); }
            }
            ctx.request_repaint_after(Duration::from_secs(3));
        }
        if self.proton.job.is_some() { ctx.request_repaint_after(Duration::from_millis(500)); }
    }

    fn install_official(&mut self, id: u32, label: &str) {
        let Some(a) = self.acc().cloned() else { return };
        if self.hook.path.is_some() { return; }
        match steam::install(&a, id) {
            Ok(()) => self.set_status(format!("Steam installe {label} en arrière-plan (confirme dans Steam s'il le demande)."), false),
            Err(e) => self.set_status(e, true),
        }
    }

    fn install_ge(&mut self, ctx: &egui::Context, r: GeRelease) {
        if self.hook.path.is_some() { return; }
        let Some(dir) = self.tools_folder() else { self.set_status("Dossier personnel introuvable.", true); return };
        self.proton.install(ctx, r, dir);
    }

    fn progress_row(&self, ui: &mut egui::Ui) {
        if let Some((tag, p)) = &self.proton.job {
            let what = if *p < 0.9 { "Téléchargement" } else { "Décompression" };
            ui.add(egui::ProgressBar::new(*p).text(format!("{what} de {tag}… {} %", (p * 100.0) as u32)).desired_width(f32::INFINITY));
        }
    }

    /// Réglages > Proton.
    pub(crate) fn proton_tab(&mut self, ui: &mut egui::Ui) {
        let muted = |ui: &mut egui::Ui, t: &str| { ui.add(egui::Label::new(RichText::new(t).size(12.5).color(pal().muted)).wrap()); };
        let demo = self.hook.demo;
        if self.proton.releases.is_none() && !self.proton.loading && !demo { self.proton.refresh(ui.ctx()); }
        let Some(dir) = self.tools_folder() else { muted(ui, "Dossier personnel introuvable."); return };
        let installed = if demo { demo_installed(&dir) } else { self.proton.installed(&dir) };
        let mut act: Option<Box<dyn FnOnce(&mut App, &egui::Context)>> = None;

        field(ui, "Proton");
        muted(ui, "Proton fait tourner les jeux Windows sous Linux. Chaque jeu Windows utilise la version choisie dans son menu Compatibilité.");
        if !steam::in_path("umu-run") {
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new("umu-run n'est pas installé : les jeux Windows hors Steam démarreront alors par Steam.").size(12.5).color(BAD)).wrap());
        }
        ui.add_space(12.0);

        // ---- Valve
        field(ui, "Proton de Valve");
        match self.acc().cloned() {
            None => muted(ui, "Steam n'est pas installé : les Proton de Valve s'installent avec lui. Les GE-Proton ci-dessous fonctionnent sans Steam."),
            Some(a) => {
                muted(ui, "Installés par Steam, gratuits, et tenus à jour par Steam. Experimental est le plus récent et convient à la plupart des jeux.");
                ui.add_space(4.0);
                for (i, (id, _, label)) in proton::OFFICIAL.into_iter().enumerate() {
                    let on = demo && i < 2 || !demo && proton::official_installed(&a, id);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(label).size(14.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if on { ui.label(RichText::new("Installé").color(OK)); }
                            else if ui.button("Installer").on_hover_text("Steam l'installe en arrière-plan, comme un jeu gratuit").clicked() {
                                act = Some(Box::new(move |app: &mut App, _: &egui::Context| app.install_official(id, label)));
                            }
                        });
                    });
                }
            }
        }
        ui.add_space(14.0);

        // ---- GE-Proton
        field(ui, "GE-Proton");
        muted(ui, "Une version de Proton faite par GloriousEggroll, avec des correctifs en plus (vidéos des jeux, certains lanceurs). Elle ne se met pas à jour toute seule : installe la nouvelle quand elle sort.");
        ui.hyperlink_to("La page de GE-Proton", proton::GE_PAGE);
        ui.add_space(6.0);
        let ges: Vec<&Custom> = installed.iter().filter(|c| c.is_ge()).collect();
        if ges.is_empty() { muted(ui, "Aucune GE-Proton installée."); }
        for c in ges {
            let users = if demo { vec![] } else { self.games_using(c) };
            ui.horizontal(|ui| {
                ui.label(RichText::new(&c.label).size(14.0));
                let n = users.len();
                if n > 0 { ui.label(RichText::new(if n == 1 { "1 jeu".to_string() } else { format!("{n} jeux") }).size(12.5).color(pal().muted)).on_hover_text(users.join("\n")); }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let armed = self.proton.remove_confirm.as_ref().is_some_and(|(f, t)| f == &c.folder && t.elapsed() < CONFIRM);
                    let label = if armed { "Confirmer la suppression" } else { "Supprimer" };
                    let tip = if n > 0 { format!("Utilisée par :\n{}\nChoisis d'abord une autre version pour ces jeux.", users.join("\n")) } else { "Retire cette version du PC".to_string() };
                    let b = ui.add_enabled(n == 0 && self.proton.job.is_none(), egui::Button::new(RichText::new(label).color(if armed { BAD } else { pal().text })));
                    if b.on_hover_text(tip).on_disabled_hover_text("Utilisée par des jeux : choisis-leur d'abord une autre version dans Compatibilité.").clicked() {
                        let c = c.clone();
                        act = Some(Box::new(move |app: &mut App, _: &egui::Context| {
                            if !armed { app.proton.remove_confirm = Some((c.folder.clone(), Instant::now())); return; }
                            app.proton.remove_confirm = None;
                            if app.hook.path.is_some() { return; }
                            let Some(dir) = app.tools_folder() else { return };
                            match proton::remove(&dir, &c) {
                                Ok(()) => { app.refresh_tools(); app.set_status(format!("{} est supprimée.", c.label), false); }
                                Err(e) => app.set_status(e, true),
                            }
                        }));
                    }
                });
            });
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Dernières versions publiées").size(13.5).color(pal().muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if self.proton.loading { "Recherche…" } else { "Actualiser" };
                if ui.add_enabled(!self.proton.loading, egui::Button::new(label)).clicked() { act = Some(Box::new(|app: &mut App, ctx: &egui::Context| app.proton.refresh(ctx))); }
            });
        });
        self.progress_row(ui);
        let releases = if demo { Some(Ok(demo_releases())) } else { self.proton.releases.clone() };
        match releases {
            None => muted(ui, "Recherche sur GitHub…"),
            Some(Err(e)) => { ui.add(egui::Label::new(RichText::new(e).size(12.5).color(BAD)).wrap()); }
            Some(Ok(list)) => {
                for (i, r) in list.into_iter().take(5).enumerate() {
                    let have = proton::has_ge(&installed, &r.tag);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&r.tag).size(14.0));
                        if i == 0 { ui.label(RichText::new("la plus récente").size(12.0).color(pal().accent)); }
                        ui.label(RichText::new(format!("{} · {}", date_fr(&r.date), proton::size_text(r.size))).size(12.5).color(pal().muted));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if have { ui.label(RichText::new("Installée").color(OK)); }
                            else if ui.add_enabled(self.proton.job.is_none(), egui::Button::new("Installer")).on_hover_text("Téléchargée depuis GitHub, vérifiée, puis rangée avec les autres versions de Proton").clicked() {
                                act = Some(Box::new(move |app: &mut App, ctx: &egui::Context| app.install_ge(ctx, r)));
                            }
                        });
                    });
                }
            }
        }
        ui.add_space(8.0);
        let note = if self.steam_on { "Une GE-Proton installée sert tout de suite aux jeux lancés par MinimalSteam ; Steam, lui, la verra après son prochain redémarrage." } else { "Une GE-Proton installée sert tout de suite aux jeux lancés par MinimalSteam, et Steam la verra à son prochain démarrage." };
        muted(ui, note);
        let home = std::env::var("HOME").unwrap_or_default();
        let shown = dir.display().to_string();
        let shown = match shown.strip_prefix(&home) { Some(rest) if !home.is_empty() => format!("~{rest}"), _ => shown };
        muted(ui, &format!("Dossier : {shown}"));
        if let Some(f) = act { let ctx = ui.ctx().clone(); f(self, &ctx); }
    }

    /// Un jeu Windows lancé alors qu'aucun Proton n'est installé.
    pub(crate) fn no_proton_modal(&mut self, ctx: &egui::Context) {
        let Some(id) = self.no_proton else { return };
        let game = self.game(id).map(|g| g.name.clone());
        let (name, subject) = match &game { Some(n) => (n.clone(), n.clone()), None => ("le jeu".to_string(), "Ce jeu".to_string()) };
        // Capture de test : on montre la fenêtre comme sur un PC sans Proton.
        let tested = self.hook.path.is_some() && self.hook.no_proton.is_some();
        let ready = !self.tools.is_empty() && self.proton.job.is_none() && !tested;
        let busy = self.proton.job.is_some();
        if self.proton.releases.is_none() && !self.proton.loading && self.hook.path.is_none() { self.proton.refresh(ctx); }
        let newest = if self.hook.demo { demo_releases().into_iter().next() } else { self.proton.releases.as_ref().and_then(|r| r.as_ref().ok()).and_then(|l| l.first().cloned()) };
        let steam = self.acc().is_some();
        let pad_focus = self.last_pad && !self.mouse_nav;
        let (mut close, mut valve, mut ge, mut all, mut play) = (false, false, false, false, false);
        let modal = egui::Modal::new(egui::Id::new("no-proton")).frame(modal_frame(ctx)).show(ctx, |ui| {
            ui.set_width((ctx.screen_rect().width() - 120.0).clamp(420.0, 560.0));
            ui.heading(if ready { "Proton est prêt" } else { "Aucun Proton installé" });
            ui.add_space(6.0);
            let text = if ready { format!("Tu peux maintenant lancer {name}.") } else { format!("{subject} est un programme Windows : il lui faut Proton pour tourner sous Linux. Installe-le en un clic, puis relance le jeu.") };
            ui.add(egui::Label::new(RichText::new(text).size(14.0)).wrap());
            ui.add_space(12.0);
            let wide = |ui: &mut egui::Ui, text: &str, enabled: bool| ui.add_enabled(enabled, egui::Button::new(RichText::new(text).size(14.5)).min_size(egui::vec2(ui.available_width(), 34.0)));
            if ready {
                let r = wide(ui, &format!("Lancer {name}"), true);
                if pad_focus && ui.ctx().memory(|m| m.focused().is_none()) { r.request_focus(); }
                play = r.clicked();
            } else if let Some((tag, p)) = &self.proton.job {
                ui.add(egui::ProgressBar::new(*p).text(format!("{tag} : {} %", (p * 100.0) as u32)).desired_width(f32::INFINITY));
                ui.add(egui::Label::new(RichText::new("Le téléchargement fait environ 600 Mo.").size(12.5).color(pal().muted)).wrap());
            } else {
                let r = wide(ui, "Installer Proton Experimental (conseillé)", steam);
                if pad_focus && steam && ui.ctx().memory(|m| m.focused().is_none()) { r.request_focus(); }
                valve = r.on_hover_text("La version de Valve, installée et tenue à jour par Steam").on_disabled_hover_text("Il faut Steam pour installer les Proton de Valve").clicked();
                ui.add_space(4.0);
                let label = match &newest { Some(r) => format!("Installer {} (sans Steam)", r.tag), None => "Recherche de la dernière GE-Proton…".to_string() };
                let r = wide(ui, &label, newest.is_some());
                if pad_focus && !steam && ui.ctx().memory(|m| m.focused().is_none()) { r.request_focus(); }
                ge = r.on_hover_text("La version de GloriousEggroll, téléchargée depuis GitHub (environ 600 Mo)").clicked();
                if self.proton.valve_asked {
                    ui.add(egui::Label::new(RichText::new("Steam installe Proton Experimental… Cette fenêtre le verra dès qu'il sera prêt.").size(12.5).color(pal().muted)).wrap());
                }
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                all = ui.button("Voir tous les choix").clicked();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = ui.add_enabled(!busy, egui::Button::new(if ready { "Fermer" } else { "Annuler" })).clicked();
                });
            });
        });
        if (modal.should_close() && !busy) || close { self.no_proton = None; self.proton.valve_asked = false; }
        if valve { self.proton.valve_asked = true; self.install_official(proton::EXPERIMENTAL, "Proton Experimental"); }
        if ge { if let Some(r) = newest { self.install_ge(ctx, r); } }
        if all { self.no_proton = None; self.proton.valve_asked = false; self.settings = true; self.settings_tab = PROTON_TAB; }
        if play { self.no_proton = None; self.proton.valve_asked = false; self.launch(id); }
    }
}

/// « 2026-12-01 » → « 1 déc. 2026 ».
fn date_fr(d: &str) -> String {
    const M: [&str; 12] = ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."];
    let p: Vec<&str> = d.split('-').collect();
    match (p.first(), p.get(1).and_then(|m| m.parse::<usize>().ok()), p.get(2).and_then(|j| j.parse::<u32>().ok())) {
        (Some(y), Some(m @ 1..=12), Some(j)) => format!("{j} {} {y}", M[m - 1]),
        _ => d.to_string(),
    }
}

fn demo_releases() -> Vec<GeRelease> {
    [("GE-Proton11-16", "2026-12-01"), ("GE-Proton11-15", "2026-11-29"), ("GE-Proton11-14", "2026-11-23"), ("GE-Proton11-13", "2026-11-23"), ("GE-Proton11-12", "2026-11-18")]
        .into_iter().map(|(t, d)| GeRelease { tag: t.into(), date: d.into(), url: String::new(), size: 598_727_793, digest: None, page: String::new() }).collect()
}

fn demo_installed(dir: &Path) -> Vec<Custom> {
    ["GE-Proton11-15-x86_64", "GE-Proton10-34"].into_iter()
        .map(|f| Custom { dir: dir.join(f), folder: f.into(), internal: f.into(), label: f.into() }).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn dates() {
        assert_eq!(super::date_fr("2026-12-01"), "1 déc. 2026");
        assert_eq!(super::date_fr(""), "");
    }
}
