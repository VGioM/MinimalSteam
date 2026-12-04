//! Réglages > Proton, et la fenêtre « Aucun Proton installé » au lancement d'un jeu Windows.

use super::*;
use proton::{Custom, Family, Release};

const CONFIRM: Duration = Duration::from_secs(4);

type Act = Option<Box<dyn FnOnce(&mut App, &egui::Context)>>;

fn muted(ui: &mut egui::Ui, t: &str) { ui.add(egui::Label::new(RichText::new(t).size(12.5).color(pal().muted)).wrap()); }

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

    /// À chaque image : téléchargements terminés, nouvelle version à signaler.
    pub(crate) fn proton_poll(&mut self, ctx: &egui::Context) {
        let test = self.hook.path.is_some();
        // Au démarrage, seulement pour les familles déjà installées : savoir s'il en sort une nouvelle.
        if !self.proton.auto_done && !test && self.loaded {
            self.proton.auto_done = true;
            if let Some(dir) = self.tools_folder() {
                let installed = self.proton.installed(&dir);
                for f in Family::ALL { if installed.iter().any(|c| c.family() == Some(f)) { self.proton.refresh(ctx, f); } }
            }
        }
        for (tag, r) in self.proton.poll() {
            match r {
                Ok(_) => {
                    self.refresh_tools();
                    let more = if self.steam_on { " Steam la verra après son prochain redémarrage." } else { "" };
                    self.set_status(format!("{tag} est installé : choisis-le dans Compatibilité.{more}"), false);
                }
                Err(e) => self.set_status(format!("{tag} : {e}"), true),
            }
        }
        if !self.proton.told && !test {
            if let Some(dir) = self.tools_folder() {
                let installed = self.proton.installed(&dir);
                let news: Vec<String> = Family::ALL.into_iter().filter_map(|f| self.proton.newer_than_installed(f, &installed).map(|r| r.tag.clone())).collect();
                if !news.is_empty() {
                    self.proton.told = true;
                    self.set_status(format!("Nouvelle version : {}. À installer dans Réglages > Proton.", news.join(" et ")), false);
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

    fn install_release(&mut self, ctx: &egui::Context, r: Release) {
        if self.hook.path.is_some() { return; }
        let Some(dir) = self.tools_folder() else { self.set_status("Dossier personnel introuvable.", true); return };
        self.proton.install(ctx, r, dir);
    }

    fn releases_of(&self, f: Family) -> Option<Result<Vec<Release>, String>> {
        if self.hook.demo { Some(Ok(demo_releases(f))) } else { self.proton.list(f).cloned() }
    }

    /// Réglages > Proton.
    pub(crate) fn proton_tab(&mut self, ui: &mut egui::Ui) {
        let demo = self.hook.demo;
        if !demo { for f in Family::ALL { if self.proton.list(f).is_none() { self.proton.refresh(ui.ctx(), f); } } }
        let Some(dir) = self.tools_folder() else { muted(ui, "Dossier personnel introuvable."); return };
        let installed = if demo { demo_installed(&dir) } else { self.proton.installed(&dir) };
        let mut act: Act = None;

        field(ui, "Proton");
        muted(ui, "Proton fait tourner les jeux Windows sous Linux. Chaque jeu Windows utilise la version choisie dans son menu Compatibilité.");
        if !steam::in_path("umu-run") {
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new("umu-run n'est pas installé : les jeux Windows hors Steam démarreront alors par Steam.").size(12.5).color(BAD)).wrap());
        }
        ui.add_space(12.0);

        // ---- Valve, par Steam
        field(ui, "Proton de Valve, par Steam");
        match self.acc().cloned() {
            None => muted(ui, "Steam n'est pas installé : ces versions s'installent avec lui. UMU-Proton, juste en dessous, est le même Proton sans Steam."),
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

        for f in Family::ALL {
            let (title, text) = match f {
                Family::Umu => ("UMU-Proton, sans Steam", "Le Proton de Valve, recompilé par l'équipe d'umu-launcher (l'outil qui lance les jeux sans Steam). Le plus proche des versions de Valve quand on se passe de Steam. Il ne se met pas à jour tout seul : installe le nouveau quand il sort."),
                Family::Ge => ("GE-Proton, sans Steam", "Une version de Proton faite par GloriousEggroll, avec des correctifs en plus (vidéos des jeux, certains lanceurs). Elle ne se met pas à jour toute seule : installe la nouvelle quand elle sort."),
            };
            field(ui, title);
            muted(ui, text);
            ui.hyperlink_to(format!("La page de {}", f.prefix()), f.page());
            ui.add_space(6.0);
            if let Some(a) = self.family_section(ui, f, &installed, &dir) { act = Some(a); }
            ui.add_space(14.0);
        }
        let note = if self.steam_on { "Une version téléchargée ici sert tout de suite aux jeux lancés par MinimalSteam ; Steam, lui, la verra après son prochain redémarrage." } else { "Une version téléchargée ici sert tout de suite aux jeux lancés par MinimalSteam, et Steam la verra à son prochain démarrage." };
        muted(ui, note);
        let home = std::env::var("HOME").unwrap_or_default();
        let shown = dir.display().to_string();
        let shown = match shown.strip_prefix(&home) { Some(rest) if !home.is_empty() => format!("~{rest}"), _ => shown };
        muted(ui, &format!("Dossier : {shown}"));
        if let Some(f) = act { let ctx = ui.ctx().clone(); f(self, &ctx); }
    }

    /// Les versions installées d'une famille, puis les dernières publiées.
    fn family_section(&mut self, ui: &mut egui::Ui, f: Family, installed: &[Custom], dir: &Path) -> Act {
        let mut act: Act = None;
        let demo = self.hook.demo;
        let mine: Vec<&Custom> = installed.iter().filter(|c| c.family() == Some(f)).collect();
        if mine.is_empty() { muted(ui, "Aucune version installée."); }
        for c in mine {
            let users = if demo { vec![] } else { self.games_using(c) };
            ui.horizontal(|ui| {
                ui.label(RichText::new(&c.label).size(14.0));
                let n = users.len();
                if n > 0 { ui.label(RichText::new(if n == 1 { "1 jeu".to_string() } else { format!("{n} jeux") }).size(12.5).color(pal().muted)).on_hover_text(users.join("\n")); }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let armed = self.proton.remove_confirm.as_ref().is_some_and(|(k, t)| k == &c.folder && t.elapsed() < CONFIRM);
                    let label = if armed { "Confirmer la suppression" } else { "Supprimer" };
                    let b = ui.add_enabled(n == 0 && self.proton.job.is_none(), egui::Button::new(RichText::new(label).color(if armed { BAD } else { pal().text })));
                    if b.on_hover_text("Retire cette version du PC").on_disabled_hover_text(format!("Utilisée par :\n{}\nChoisis-leur d'abord une autre version dans Compatibilité.", users.join("\n"))).clicked() {
                        let (c, dir) = (c.clone(), dir.to_path_buf());
                        act = Some(Box::new(move |app: &mut App, _: &egui::Context| {
                            if !armed { app.proton.remove_confirm = Some((c.folder.clone(), Instant::now())); return; }
                            app.proton.remove_confirm = None;
                            if app.hook.path.is_some() { return; }
                            match proton::remove(&dir, &c) {
                                Ok(()) => { app.refresh_tools(); app.set_status(format!("{} est supprimé.", c.label), false); }
                                Err(e) => app.set_status(e, true),
                            }
                        }));
                    }
                });
            });
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Dernières versions publiées").size(13.5).color(pal().muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let loading = self.proton.loading[f.index()];
                if ui.add_enabled(!loading, egui::Button::new(if loading { "Recherche…" } else { "Actualiser" })).clicked() {
                    act = Some(Box::new(move |app: &mut App, ctx: &egui::Context| app.proton.refresh(ctx, f)));
                }
            });
        });
        if let Some((tag, p)) = self.proton.job.as_ref().filter(|j| Family::of(&j.0) == Some(f)) {
            let what = if *p < 0.9 { "Téléchargement" } else { "Décompression" };
            ui.add(egui::ProgressBar::new(*p).text(format!("{what} de {tag}… {} %", (p * 100.0) as u32)).desired_width(f32::INFINITY));
        }
        match self.releases_of(f) {
            None => muted(ui, "Recherche sur GitHub…"),
            Some(Err(e)) => { ui.add(egui::Label::new(RichText::new(e).size(12.5).color(BAD)).wrap()); }
            Some(Ok(list)) => {
                let shown = if f == Family::Umu { 3 } else { 5 };
                for (i, r) in list.into_iter().take(shown).enumerate() {
                    let have = proton::has_ge(installed, &r.tag);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&r.tag).size(14.0));
                        if i == 0 { ui.label(RichText::new("la plus récente").size(12.0).color(pal().accent)); }
                        ui.label(RichText::new(format!("{} · {}", date_fr(&r.date), proton::size_text(r.size))).size(12.5).color(pal().muted));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if have { ui.label(RichText::new("Installé").color(OK)); }
                            else if ui.add_enabled(self.proton.job.is_none(), egui::Button::new("Installer")).on_hover_text("Téléchargé depuis GitHub, vérifié, puis rangé avec les autres versions de Proton").clicked() {
                                act = Some(Box::new(move |app: &mut App, ctx: &egui::Context| app.install_release(ctx, r)));
                            }
                        });
                    });
                }
            }
        }
        act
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
        if self.proton.list(Family::Umu).is_none() && self.hook.path.is_none() { self.proton.refresh(ctx, Family::Umu); }
        let newest = self.releases_of(Family::Umu).and_then(|r| r.ok()).and_then(|l| l.into_iter().next());
        let steam = self.acc().is_some();
        let pad_focus = self.last_pad && !self.mouse_nav;
        let (mut close, mut valve, mut umu, mut all, mut play) = (false, false, false, false, false);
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
                muted(ui, "Le téléchargement fait environ 500 à 600 Mo.");
            } else {
                let r = wide(ui, "Installer Proton Experimental, par Steam (conseillé)", steam);
                if pad_focus && steam && ui.ctx().memory(|m| m.focused().is_none()) { r.request_focus(); }
                valve = r.on_hover_text("La version de Valve, installée et tenue à jour par Steam").on_disabled_hover_text("Il faut Steam pour installer les Proton de Valve").clicked();
                ui.add_space(4.0);
                let label = match &newest { Some(r) => format!("Installer {}, sans Steam", r.tag), None => "Recherche de la dernière UMU-Proton…".to_string() };
                let r = wide(ui, &label, newest.is_some());
                if pad_focus && !steam && ui.ctx().memory(|m| m.focused().is_none()) { r.request_focus(); }
                umu = r.on_hover_text("Le même Proton de Valve, recompilé par umu-launcher et téléchargé depuis GitHub (environ 500 Mo)").clicked();
                if self.proton.valve_asked { muted(ui, "Steam installe Proton Experimental… Cette fenêtre le verra dès qu'il sera prêt."); }
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                all = ui.button("Voir tous les choix").on_hover_text("Les autres versions, dont GE-Proton").clicked();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = ui.add_enabled(!busy, egui::Button::new(if ready { "Fermer" } else { "Annuler" })).clicked();
                });
            });
        });
        let leave = |app: &mut App| { app.no_proton = None; app.proton.valve_asked = false; };
        if (modal.should_close() && !busy) || close { leave(self); }
        if valve { self.proton.valve_asked = true; self.install_official(proton::EXPERIMENTAL, "Proton Experimental"); }
        if umu { if let Some(r) = newest { self.install_release(ctx, r); } }
        if all { leave(self); self.settings = true; self.settings_tab = PROTON_TAB; }
        if play { leave(self); self.launch(id); }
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

fn demo_releases(f: Family) -> Vec<Release> {
    let list: &[(&str, &str, u64)] = match f {
        Family::Umu => &[("UMU-Proton-11.0-2e", "2026-11-18", 507_503_745), ("UMU-Proton-10.0-4", "2026-03-30", 491_237_448), ("UMU-Proton-9.0-4e", "2025-05-04", 443_481_943)],
        Family::Ge => &[("GE-Proton11-16", "2026-12-01", 598_727_793), ("GE-Proton11-15", "2026-11-29", 598_704_504), ("GE-Proton11-14", "2026-11-23", 598_620_532), ("GE-Proton11-13", "2026-11-23", 598_647_969), ("GE-Proton11-12", "2026-11-18", 598_600_000)],
    };
    list.iter().map(|(t, d, s)| Release { family: f, tag: t.to_string(), date: d.to_string(), url: String::new(), size: *s, digest: None, sha512: None, page: String::new() }).collect()
}

fn demo_installed(dir: &Path) -> Vec<Custom> {
    ["UMU-Proton-11.0-2e", "GE-Proton11-15-x86_64", "GE-Proton10-34"].into_iter()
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
