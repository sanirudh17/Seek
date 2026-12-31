//! The sidebar's Network and WSL groups: network drives, the computers around
//! this one (see network.rs), Windows' own network locations and Linux
//! distributions. All of it is found, nothing is typed in, and a slow or
//! missing server never holds the window up.

use super::*;
use gpui_component::menu::ContextMenuExt;
use gpui_component_assets::IconName as Glyph;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Group {
    Network,
    Wsl,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Found {
    /// Network drives: what the row says and where it leads.
    pub drives: Vec<(String, PathBuf)>,
    /// "Add a network location" in Windows.
    pub locations: Vec<(String, PathBuf)>,
    pub distros: Vec<(String, PathBuf)>,
}

/// How long a look around the network stays good.
const LOOK_AGAIN: std::time::Duration = std::time::Duration::from_secs(180);

/// The computers whose shared folders this account has opened: Windows keeps
/// each as `##server#share`.
fn used_servers(keys: &[String]) -> Vec<String> {
    let mut servers: Vec<String> = keys
        .iter()
        .filter_map(|key| key.strip_prefix("##")?.split('#').next())
        .filter(|s| !s.is_empty() && !s.to_lowercase().starts_with("wsl") && !s.eq_ignore_ascii_case("localhost"))
        .map(str::to_string)
        .collect();
    servers.sort_by_key(|s| s.to_lowercase());
    servers.dedup_by_key(|s| s.to_lowercase());
    servers
}

/// Each network location is a folder holding a `target.lnk`. The shortcut is
/// read, never followed.
fn network_locations() -> Vec<(String, PathBuf)> {
    use windows::{
        Win32::{
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
                IPersistFile, STGM_READ,
            },
            UI::Shell::{IShellLinkW, SLGP_RAWPATH, ShellLink},
        },
        core::{Interface, PCWSTR},
    };
    let Some(roaming) = std::env::var_os("APPDATA") else { return vec![] };
    let folder = PathBuf::from(roaming).join(r"Microsoft\Windows\Network Shortcuts");
    let entries: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().take(64).map(|e| e.path()).collect();
    if entries.is_empty() {
        return vec![];
    }
    let mut found = vec![];
    unsafe {
        let ready = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        for entry in entries {
            let target = || -> windows::core::Result<PathBuf> {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                let name = wide(&entry.join("target.lnk").to_string_lossy());
                link.cast::<IPersistFile>()?.Load(PCWSTR(name.as_ptr()), STGM_READ)?;
                let mut path = [0u16; 1024];
                link.GetPath(&mut path, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
                let end = path.iter().position(|c| *c == 0).unwrap_or(0);
                Ok(PathBuf::from(String::from_utf16_lossy(&path[..end])))
            };
            if let (Ok(target), Some(name)) = (target(), entry.file_name())
                && target.to_string_lossy().starts_with(r"\\")
            {
                found.push((name.to_string_lossy().into_owned(), target));
            }
        }
        if ready {
            CoUninitialize();
        }
    }
    found.sort();
    found
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}
fn subkeys(path: &str) -> Vec<String> {
    use windows_sys::Win32::System::Registry::*;
    let mut names = Vec::new();
    unsafe {
        let mut key = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, wide(path).as_ptr(), 0, KEY_READ, &mut key) != 0 {
            return names;
        }
        for index in 0..256 {
            let mut name = [0u16; 256];
            let mut length = name.len() as u32;
            let none = std::ptr::null_mut();
            if RegEnumKeyExW(key, index, name.as_mut_ptr(), &mut length, std::ptr::null(), none, std::ptr::null_mut(), std::ptr::null_mut()) != 0 {
                break;
            }
            names.push(String::from_utf16_lossy(&name[..length as usize]));
        }
        RegCloseKey(key);
    }
    names
}
fn text(path: &str, value: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::*;
    let mut buffer = [0u16; 1024];
    let mut bytes = std::mem::size_of_val(&buffer) as u32;
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(path).as_ptr(),
            wide(value).as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    let end = buffer.iter().position(|c| *c == 0).unwrap_or(0);
    (read == 0 && end > 0).then(|| String::from_utf16_lossy(&buffer[..end]))
}
/// `\\server\photos` on Z: reads "photos (Z:)", as Windows writes it.
fn drive_label(letter: char, remote: Option<&str>) -> String {
    match remote.and_then(|r| r.trim_end_matches('\\').rsplit('\\').next()).filter(|s| !s.is_empty()) {
        Some(share) => format!("{share} ({letter}:)"),
        None => format!("Network drive ({letter}:)"),
    }
}
/// `\\server\share\folder` reads "folder", with a bare server as itself.
fn share_label(path: &Path) -> String {
    let text = path.to_string_lossy();
    text.trim_end_matches('\\').rsplit('\\').next().unwrap_or(&text).to_owned()
}
/// The distributions people open; Docker's own machinery is left out.
fn distro(name: &str) -> Option<(String, PathBuf)> {
    (!name.is_empty() && !name.starts_with("docker-desktop"))
        .then(|| (name.to_owned(), PathBuf::from(format!(r"\\wsl.localhost\{name}\"))))
}
/// Runs off the interface thread.
pub(super) fn find(roots: &[PathBuf]) -> Found {
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    let mut letters: Vec<char> = subkeys("Network")
        .into_iter()
        .filter_map(|name| name.chars().next().filter(|c| c.is_ascii_alphabetic() && name.len() == 1))
        .map(|c| c.to_ascii_uppercase())
        .collect();
    for root in roots {
        let root = root.to_string_lossy();
        let root = root.trim_start_matches(r"\\?\");
        // Asks Windows for the kind only, never the server.
        if root.len() == 3 && root.ends_with(r":\") && unsafe { GetDriveTypeW(wide(root).as_ptr()) } == 4 {
            letters.push(root.as_bytes()[0].to_ascii_uppercase() as char);
        }
    }
    letters.sort_unstable();
    letters.dedup();
    const LXSS: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
    let mut distros: Vec<_> = subkeys(LXSS)
        .iter()
        .filter_map(|id| distro(&text(&format!(r"{LXSS}\{id}"), "DistributionName")?))
        .collect();
    distros.sort();
    Found {
        drives: letters
            .into_iter()
            .map(|c| {
                let remote = text(&format!(r"Network\{c}"), "RemotePath");
                (drive_label(c, remote.as_deref()), PathBuf::from(format!(r"{c}:\")))
            })
            .collect(),
        locations: network_locations(),
        distros,
    }
}

impl Seek {
    /// Looks around the network by itself while the group is open, at most
    /// every few minutes. What it finds appears as it is found.
    pub(super) fn look_for_computers(&mut self, cx: &mut Context<Self>) {
        if self.preferences.network_collapsed || self.places.looked.is_some_and(|at| at.elapsed() < LOOK_AGAIN) {
            return;
        }
        let first = self.places.looked.is_none();
        self.places.looked = Some(std::time::Instant::now());
        let (send, receive) = async_channel::unbounded();
        std::thread::spawn(move || {
            const USED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\MountPoints2";
            crate::network::computers(used_servers(&subkeys(USED)), |list| {
                let _ = send.try_send(list);
            });
        });
        self.places.look = cx.spawn(async move |this, cx| {
            let mut last = None;
            while let Ok(list) = receive.recv().await {
                // A second look replaces the list only once it is complete,
                // so nothing blinks away while it runs.
                if first {
                    let shown = list.clone();
                    let _ = this.update(cx, |this, cx| {
                        this.places.computers = shown;
                        cx.notify();
                    });
                }
                last = Some(list);
            }
            let _ = this.update(cx, |this, cx| {
                if let Some(list) = last.filter(|list| *list != this.places.computers) {
                    this.places.computers = list;
                    cx.notify();
                }
            });
        });
    }

    /// Whether this location is a network drive, which the Network group
    /// lists instead of This PC.
    pub(super) fn is_network_drive(&self, path: &Path) -> bool {
        self.places.found.drives.iter().any(|(_, drive)| drive == path)
    }

    /// The Network and WSL groups, under This PC. WSL shows only where a
    /// Linux distribution is installed.
    pub(super) fn network_groups(&self, p: crate::appearance::Palette, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut parts = vec![self.group_head(Group::Network, p, cx)];
        if !self.preferences.network_collapsed {
            let mut body = div().flex().flex_col().gap(px(4.));
            for (index, (label, path)) in self.places.found.drives.iter().enumerate() {
                body = body.child(self.place_row(("network-drive", index), label.clone(), path.clone(), "seek/server.svg", None, p, cx));
            }
            for (index, (label, path)) in self.places.computers.iter().enumerate() {
                body = body.child(self.place_row(("network-computer", index), label.clone(), path.clone(), "icons/monitor.svg", None, p, cx));
            }
            for (index, (label, path)) in self.places.found.locations.iter().enumerate() {
                body = body.child(self.place_row(("network-location", index), label.clone(), path.clone(), "seek/server.svg", None, p, cx));
            }
            // Folders typed in with an earlier version.
            for (index, path) in self.preferences.network_places.iter().enumerate() {
                body = body.child(self.place_row(("network-place", index), share_label(path), path.clone(), "seek/server.svg", Some(path.clone()), p, cx));
            }
            parts.push(body.into_any_element());
        }
        if !self.places.found.distros.is_empty() {
            parts.push(self.group_head(Group::Wsl, p, cx));
            if !self.preferences.wsl_collapsed {
                let mut body = div().flex().flex_col().gap(px(4.));
                for (index, (label, path)) in self.places.found.distros.iter().enumerate() {
                    body = body.child(self.place_row(("wsl", index), label.clone(), path.clone(), "icons/square-terminal.svg", None, p, cx));
                }
                parts.push(body.into_any_element());
            }
        }
        parts
    }

    fn group_head(&self, group: Group, p: crate::appearance::Palette, cx: &mut Context<Self>) -> AnyElement {
        let (label, closed) = match group {
            Group::Network => ("Network", self.preferences.network_collapsed),
            Group::Wsl => ("WSL", self.preferences.wsl_collapsed),
        };
        div()
            .mt_3()
            .mb_1()
            .h(px(30.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .child(
                div()
                    .id(label)
                    .role(Role::Button)
                    .aria_label(format!("{} {label}", if closed { "Expand" } else { "Collapse" }))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(crate::tokens::RADIUS_ROW)
                    .cursor_pointer()
                    .line_height(px(20.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.muted)
                    .hover(move |s| s.text_color(p.text).bg(p.hover))
                    .child(
                        div().size(px(16.)).flex_shrink_0().flex().items_center().justify_center().child(
                            Icon::new(if closed { Glyph::ChevronRight } else { Glyph::ChevronDown })
                                .size(px(12.))
                                .text_color(p.muted),
                        ),
                    )
                    .child(label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let closed = match group {
                            Group::Network => &mut this.preferences.network_collapsed,
                            Group::Wsl => &mut this.preferences.wsl_collapsed,
                        };
                        *closed = !*closed;
                        this.look_for_computers(cx);
                        this.save_preferences(window, cx);
                    })),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn place_row(
        &self,
        id: (&'static str, usize),
        label: String,
        path: PathBuf,
        icon: &'static str,
        added: Option<PathBuf>,
        p: crate::appearance::Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = self.scope.as_ref() == Some(&path) && !self.on_page();
        let owner = cx.entity().downgrade();
        let (open, over, drop, external, menu_path) = (path.clone(), path.clone(), path.clone(), path.clone(), path.clone());
        let full = path.to_string_lossy().into_owned();
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(label.clone())
            .h(px(32.))
            .px_2()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .rounded(crate::tokens::RADIUS_ROW)
            .cursor_pointer()
            .text_color(p.text)
            .map(|d| {
                if selected && !self.vertical_tabs() {
                    if p.glass.on { crate::liquid::on(d, p) } else { d.bg(p.hover) }
                } else {
                    d.hover(move |s| s.bg(p.hover))
                }
            })
            .child(
                Icon::empty()
                    .path(icon)
                    .size(px(16.))
                    .text_color(p.accent.opacity(if selected { 1. } else { 0.8 })),
            )
            .child(div().flex_1().min_w_0().truncate().child(label))
            .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(full.clone()).build(window, cx))
            .drag_over::<super::daily::FilesDrag>(move |style, drag, _, _| {
                if super::daily::drop_allowed(&drag.paths, &over) { style.bg(p.accent.opacity(0.22)) } else { style }
            })
            .on_drop(cx.listener(move |this, drag: &super::daily::FilesDrag, window, cx| {
                this.drop_files(drag, drop.clone(), window, cx)
            }))
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(p.accent.opacity(0.22)))
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                this.drop_external(paths, Some(external.clone()), window, cx)
            }))
            .on_click(cx.listener(move |this, _, window, cx| this.scope_to(Some(open.clone()), window, cx)))
            .context_menu(move |menu, window, _| {
                let menu = super::daily::place_menu(menu, owner.clone(), menu_path.clone(), window);
                let Some(added) = added.clone() else { return menu };
                let owner = owner.clone();
                menu.separator().item(
                    super::daily::icon_item("Remove from sidebar", "menu/remove-place.svg").on_click(move |_, window, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            this.preferences.network_places.retain(|p| *p != added);
                            this.save_preferences(window, cx);
                        });
                    }),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{distro, drive_label, share_label, used_servers};
    use std::path::{Path, PathBuf};
    #[test]
    fn names_and_addresses_read_as_windows_writes_them() {
        assert_eq!(drive_label('Z', Some(r"\\nas\photos")), "photos (Z:)");
        assert_eq!(drive_label('Y', None), "Network drive (Y:)");
        assert_eq!(share_label(Path::new(r"\\nas\photos\2026")), "2026");
        assert_eq!(distro("Ubuntu").unwrap().1, PathBuf::from(r"\\wsl.localhost\Ubuntu\"));
        assert!(distro("docker-desktop-data").is_none());
        let used = ["##NAS#photos", "##nas#music", "##wsl.localhost#Ubuntu", "C", "{12-ab}"].map(String::from);
        assert_eq!(used_servers(&used), ["NAS"]);
    }
}
