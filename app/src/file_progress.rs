//! Windows completion events, delivered from the file-operation STA to the UI.
#![allow(non_snake_case)]
use windows::{
    Win32::{System::Com::CoTaskMemFree, UI::Shell::*},
    core::{HRESULT, PCWSTR, Ref, Result},
};
/// How far an operation has come.
#[derive(Clone, Debug, PartialEq)]
pub enum Progress {
    /// The Shell's own points, for operations without a transfer view.
    Points(u32, u32),
    Transfer(Transfer),
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transfer {
    pub bytes: (u64, u64),
    pub items: (u64, u64),
    /// The item being worked on.
    pub name: String,
}
/// Stands in for the Shell's progress window: its numbers go to Seek.
#[windows::core::implement(IOperationsProgressDialog)]
pub struct TransferProgress {
    updates: async_channel::Sender<crate::file_ops::Reply>,
    state: std::sync::Mutex<(Transfer, Option<std::time::Instant>)>,
    started: std::time::Instant,
}
/// A large transfer reports many times a second; the eye needs ten.
const REPORT_EVERY: std::time::Duration = std::time::Duration::from_millis(100);
impl TransferProgress {
    pub fn new(updates: async_channel::Sender<crate::file_ops::Reply>) -> Self {
        Self { updates, state: Default::default(), started: std::time::Instant::now() }
    }
    fn report(&self, change: impl FnOnce(&mut Transfer)) {
        let Ok(mut state) = self.state.lock() else { return };
        change(&mut state.0);
        if state.1.is_some_and(|at| at.elapsed() < REPORT_EVERY) {
            return;
        }
        state.1 = Some(std::time::Instant::now());
        let _ = self.updates.try_send(crate::file_ops::Reply {
            result: Ok(()),
            refresh: vec![],
            removed: vec![],
            finished: false,
            progress: Some(Progress::Transfer(state.0.clone())),
            history: None,
        });
    }
}
impl IOperationsProgressDialog_Impl for TransferProgress_Impl {
    fn StartProgressDialog(&self, _: windows::Win32::Foundation::HWND, _: u32) -> Result<()> {
        Ok(())
    }
    fn StopProgressDialog(&self) -> Result<()> {
        Ok(())
    }
    fn SetOperation(&self, _: SPACTION) -> Result<()> {
        Ok(())
    }
    fn SetMode(&self, _: u32) -> Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u64, _: u64, size: u64, sizes: u64, item: u64, items: u64) -> Result<()> {
        self.report(|t| {
            t.bytes = (size, sizes);
            t.items = (item, items);
        });
        Ok(())
    }
    fn UpdateLocations(&self, _: Ref<IShellItem>, _: Ref<IShellItem>, item: Ref<IShellItem>) -> Result<()> {
        if let Some(name) = display_name(item.as_ref(), SIGDN_NORMALDISPLAY) {
            let name = String::from_utf16_lossy(&name);
            self.report(|t| t.name = name);
        }
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
    fn GetMilliseconds(&self, elapsed: *mut u64, remaining: *mut u64) -> Result<()> {
        unsafe {
            if !elapsed.is_null() {
                *elapsed = self.started.elapsed().as_millis() as u64;
            }
            if !remaining.is_null() {
                *remaining = 0;
            }
        }
        Ok(())
    }
    /// Asked between chunks of a file, so a pause or a stop holds even in
    /// the middle of a large one. Pausing waits here.
    fn GetOperationStatus(&self) -> Result<PropertiesSystem::PDOPSTATUS> {
        Ok(if crate::operation_control::check().is_err() {
            PropertiesSystem::PDOPS_CANCELLED
        } else {
            PropertiesSystem::PDOPS_RUNNING
        })
    }
}
#[windows::core::implement(IFileOperationProgressSink)]
pub struct OperationProgress {
    pub updates: async_channel::Sender<crate::file_ops::Reply>,
    pub targets: Vec<std::path::PathBuf>,
    pub journal: Option<crate::operation_journal::Context>,
    pub evidence_roots: Vec<std::path::PathBuf>,
    pub required:
        std::collections::HashMap<std::path::PathBuf, crate::operation_journal::Fingerprint>,
    pub proofs: std::sync::Mutex<Vec<DeferredProof>>,
    /// Record only `targets` (the selected items) in the history, not items
    /// the Shell reports from inside them.
    pub record_only_targets: bool,
    /// `targets` by case-folded path, built on first use: matching each
    /// callback against every target was quadratic for large selections.
    pub target_index: std::sync::OnceLock<std::collections::HashMap<Vec<u8>, usize>>,
    /// `evidence_roots` the same way.
    pub evidence_index: std::sync::OnceLock<std::collections::HashMap<Vec<u8>, usize>>,
    pub copy_targets:
        std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, (std::path::PathBuf, bool)>>,
    pub move_sources: std::sync::Mutex<
        std::collections::HashMap<std::path::PathBuf, crate::operation_journal::Fingerprint>,
    >,
}
pub struct DeferredProof {
    action: String,
    source: crate::operation_journal::WirePath,
    target: Option<crate::operation_journal::WirePath>,
    before: crate::operation_journal::Fingerprint,
    target_key: Option<(u64, [u8; 16])>,
    fresh: bool,
}
fn target_key(target: Option<&IShellItem>) -> Option<(u64, [u8; 16])> {
    use std::os::windows::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .access_mode(0x80)
        .share_mode(7)
        .custom_flags(0x02000000 | 0x00200000 | 0x00100000)
        .open(path(target)?.path())
        .ok()?;
    crate::operation_journal::Fingerprint::key(&file).ok()
}
fn display_name(item: Option<&IShellItem>, kind: SIGDN) -> Option<Vec<u16>> {
    let raw = unsafe { item?.GetDisplayName(kind) }.ok()?;
    let value = unsafe { raw.as_wide().to_vec() };
    unsafe {
        CoTaskMemFree(Some(raw.0.cast()));
    }
    Some(value)
}
pub(crate) fn path(item: Option<&IShellItem>) -> Option<crate::operation_journal::WirePath> {
    display_name(item, SIGDN_FILESYSPATH).map(crate::operation_journal::WirePath)
}
/// The entry of `list` at `path`, compared case-insensitively. `index`
/// (built on first use) keeps each lookup constant-time: scanning the list
/// per Shell callback was quadratic for large selections.
fn find_folded<'a>(
    list: &'a [std::path::PathBuf],
    index: &std::sync::OnceLock<std::collections::HashMap<Vec<u8>, usize>>,
    path: &std::path::Path,
) -> Option<&'a std::path::PathBuf> {
    let fold = |path: &std::path::Path| {
        let mut key = seek_engine::paths::internal(path);
        key.make_ascii_lowercase();
        key
    };
    let index = index.get_or_init(|| list.iter().enumerate().map(|(i, p)| (fold(p), i)).collect());
    if let Some(&i) = index.get(&fold(path)) {
        return Some(&list[i]);
    }
    // Non-ASCII names compare case-insensitively beyond ASCII folding.
    let key = seek_engine::paths::internal(path);
    if key.is_ascii() {
        return None;
    }
    list.iter().find(|p| seek_engine::paths::cmp_ci(&seek_engine::paths::internal(p), &key).is_eq())
}
impl OperationProgress {
    /// Whether this item's events belong in the operation history.
    fn recorded(&self, item: Option<&IShellItem>) -> bool {
        !self.record_only_targets
            || path(item).is_some_and(|item| self.target(&item.path()).is_some())
    }
    /// The selected item at this path, if it is one.
    fn target(&self, path: &std::path::Path) -> Option<&std::path::PathBuf> {
        find_folded(&self.targets, &self.target_index, path)
    }
    /// Append to the job's history; a permanent delete's items are buffered.
    fn record(
        &self,
        journal: &crate::operation_journal::Context,
        event: crate::operation_journal::Event,
    ) -> Result<()> {
        if self.record_only_targets {
            journal.append_buffered(event)
        } else {
            journal.append(event)
        }
    }
    fn before(
        &self,
        action: &str,
        source: Option<&IShellItem>,
        folder: Option<&IShellItem>,
        name: Option<&PCWSTR>,
    ) -> Result<()> {
        crate::operation_control::check()
            .map_err(|e| windows::core::Error::new(windows::Win32::Foundation::E_ABORT, e))?;
        if let Some(source) = path(source)
            && let Some((_, expected)) = self.required.iter().find(|(path, _)| {
                seek_engine::paths::cmp_ci(
                    &seek_engine::paths::internal(path),
                    &seek_engine::paths::internal(&source.path()),
                )
                .is_eq()
            })
            && !crate::operation_journal::Fingerprint::at(&source.path())
                .as_ref()
                .is_some_and(|current| current.compatible(expected))
        {
            return Err(windows::core::Error::new(
                windows::Win32::Foundation::E_ABORT,
                "The item changed before the operation. Its inverse was stopped.",
            ));
        }
        if matches!(action, "move" | "delete" | "copy")
            && self.journal.is_some()
            && let Some(source) = path(source)
            && find_folded(&self.evidence_roots, &self.evidence_index, &source.path()).is_some()
            && let Some(identity) = crate::operation_journal::Fingerprint::at(&source.path())
        {
            self.move_sources
                .lock()
                .map_err(|_| {
                    windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL)
                })?
                .insert(source.path(), identity);
        }
        crate::operation_control::check()
            .map_err(|e| windows::core::Error::new(windows::Win32::Foundation::E_ABORT, e))?;
        if let Some(journal) = &self.journal
            && self.recorded(source)
        {
            self.record(journal, crate::operation_journal::Event::Before {
                job: journal.job,
                action: action.into(),
                source: path(source),
                folder: path(folder),
                name: name
                    .filter(|name| !name.is_null())
                    .map(|name| unsafe { name.as_wide().to_vec() }),
                proof: matches!(action, "copy" | "move")
                    && path(source).is_some_and(|source| {
                        self.move_sources
                            .lock()
                            .ok()
                            .and_then(|sources| {
                                sources
                                    .get(&source.path())
                                    .map(|identity| identity.directory)
                            })
                            .unwrap_or(false)
                    }),
            })?;
        }
        Ok(())
    }
    fn after(
        &self,
        action: &str,
        source: Option<&IShellItem>,
        target: Option<&IShellItem>,
        hresult: HRESULT,
    ) -> Result<()> {
        let identity = if matches!(action, "move" | "delete" | "copy") {
            path(source)
                .and_then(|source| self.move_sources.lock().ok()?.remove(&source.path()))
                .and_then(|before| {
                    let fresh_copy = if action == "copy" {
                        let prediction = path(source).and_then(|source| {
                            self.copy_targets.lock().ok()?.remove(&source.path())
                        });
                        prediction.is_some_and(|(predicted, existed)| {
                            !existed
                                || path(target).is_some_and(|actual| {
                                    !seek_engine::paths::cmp_ci(
                                        &seek_engine::paths::internal(&predicted),
                                        &seek_engine::paths::internal(&actual.path()),
                                    )
                                    .is_eq()
                                })
                        })
                    } else {
                        true
                    };
                    if before.directory && matches!(action, "copy" | "move") {
                        let source = path(source)?;
                        self.proofs.lock().ok()?.push(DeferredProof {
                            action: action.into(),
                            source,
                            target: path(target),
                            target_key: target_key(target),
                            before,
                            fresh: fresh_copy
                                && crate::operation_journal::item_completed(hresult.0),
                        });
                        return None;
                    }
                    let after = crate::operation_journal::Fingerprint::at(&path(target)?.path())?;
                    let valid = if action == "copy" || action == "move" {
                        before.directory == after.directory
                            && before.bytes == after.bytes
                            && before.content_hash.is_some()
                            && before.content_hash == after.content_hash
                    } else {
                        before == after
                    };
                    let fresh_copy = fresh_copy
                        && (action != "copy"
                            || before.volume != after.volume
                            || before.id != after.id);
                    (crate::operation_journal::item_completed(hresult.0) && valid && fresh_copy)
                        .then_some(after)
                })
        } else {
            None
        };
        if let Some(journal) = &self.journal
            && self.recorded(source)
        {
            self.record(journal, crate::operation_journal::Event::After {
                job: journal.job,
                action: action.into(),
                source: path(source),
                target: path(target),
                parsing_name: display_name(target, SIGDN_DESKTOPABSOLUTEPARSING),
                hresult: hresult.0,
                identity,
            })?;
        }
        Ok(())
    }
}
impl IFileOperationProgressSink_Impl for OperationProgress_Impl {
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _hr: HRESULT) -> Result<()> {
        let proofs =
            std::mem::take(&mut *self.proofs.lock().map_err(|_| {
                windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL)
            })?);
        if let Some(journal) = &self.journal {
            for proof in proofs {
                let identity = proof
                    .target
                    .as_ref()
                    .and_then(|target| crate::operation_journal::Fingerprint::at(&target.path()))
                    .filter(|after| {
                        proof.fresh
                            && Some((after.volume, after.id)) == proof.target_key
                            && after.directory == proof.before.directory
                            && after.bytes == proof.before.bytes
                            && after.content_hash.is_some()
                            && after.content_hash == proof.before.content_hash
                    });
                journal.append(crate::operation_journal::Event::Proof {
                    job: journal.job,
                    action: proof.action,
                    source: Some(proof.source),
                    target: proof.target,
                    identity,
                })?;
            }
        }
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, source: Ref<IShellItem>, name: &PCWSTR) -> Result<()> {
        self.before("rename", source.as_ref(), None, Some(name))
    }
    fn PostRenameItem(
        &self,
        _: u32,
        source: Ref<IShellItem>,
        _: &PCWSTR,
        hr: HRESULT,
        target: Ref<IShellItem>,
    ) -> Result<()> {
        self.after("rename", source.as_ref(), target.as_ref(), hr)
    }
    fn PreMoveItem(
        &self,
        _: u32,
        source: Ref<IShellItem>,
        folder: Ref<IShellItem>,
        name: &PCWSTR,
    ) -> Result<()> {
        self.before("move", source.as_ref(), folder.as_ref(), Some(name))
    }
    fn PostMoveItem(
        &self,
        _: u32,
        source: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        hr: HRESULT,
        target: Ref<IShellItem>,
    ) -> Result<()> {
        self.after("move", source.as_ref(), target.as_ref(), hr)
    }
    fn PreCopyItem(
        &self,
        flags: u32,
        source: Ref<IShellItem>,
        folder: Ref<IShellItem>,
        name: &PCWSTR,
    ) -> Result<()> {
        if let (Some(source), Some(folder)) = (path(source.as_ref()), path(folder.as_ref())) {
            use std::os::windows::ffi::OsStringExt;
            let source = source.path();
            let name = if name.is_null() || unsafe { name.as_wide() }.is_empty() {
                source.file_name().unwrap_or_default().to_owned()
            } else {
                std::ffi::OsString::from_wide(unsafe { name.as_wide() })
            };
            let predicted = folder.path().join(name);
            let existed = flags & TSF_OVERWRITE_EXIST.0 as u32 != 0
                || !std::fs::symlink_metadata(&predicted)
                    .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
            if let Ok(mut targets) = self.copy_targets.lock() {
                targets.insert(source, (predicted, existed));
            }
        }
        self.before("copy", source.as_ref(), folder.as_ref(), Some(name))
    }
    fn PostCopyItem(
        &self,
        flags: u32,
        source: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        hr: HRESULT,
        target: Ref<IShellItem>,
    ) -> Result<()> {
        if flags & TSF_OVERWRITE_EXIST.0 as u32 != 0
            && let Some(source) = path(source.as_ref())
            && let Ok(mut copies) = self.copy_targets.lock()
        {
            copies.remove(&source.path());
        }
        self.after("copy", source.as_ref(), target.as_ref(), hr)
    }
    fn PreDeleteItem(&self, _: u32, source: Ref<IShellItem>) -> Result<()> {
        self.before("delete", source.as_ref(), None, None)
    }
    fn PostDeleteItem(
        &self,
        _: u32,
        item: Ref<IShellItem>,
        _hr: HRESULT,
        target: Ref<IShellItem>,
    ) -> Result<()> {
        self.after("delete", item.as_ref(), target.as_ref(), _hr)?;
        if _hr.is_err() {
            return Ok(());
        }
        if let Some(item) = item.as_ref() {
            use std::os::windows::ffi::OsStringExt;
            if let Ok(raw) = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) } {
                let path = unsafe {
                    std::path::PathBuf::from(std::ffi::OsString::from_wide(raw.as_wide()))
                };
                unsafe {
                    CoTaskMemFree(Some(raw.0.cast()));
                }
                if let Some(target) = self.target(&path)
                    && std::fs::symlink_metadata(target)
                    .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
                {
                    let _ = self.updates.try_send(crate::file_ops::Reply {
                        result: Ok(()),
                        refresh: vec![],
                        removed: vec![target.clone()],
                        finished: false,
                        progress: None,
                        history: None,
                    });
                }
            }
        }
        Ok(())
    }
    fn PreNewItem(&self, _: u32, folder: Ref<IShellItem>, name: &PCWSTR) -> Result<()> {
        self.before("new", None, folder.as_ref(), Some(name))
    }
    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        hr: HRESULT,
        target: Ref<IShellItem>,
    ) -> Result<()> {
        self.after("new", None, target.as_ref(), hr)
    }
    fn UpdateProgress(&self, total: u32, done: u32) -> Result<()> {
        crate::operation_control::check()
            .map_err(|e| windows::core::Error::new(windows::Win32::Foundation::E_ABORT, e))?;
        let _ = self.updates.try_send(crate::file_ops::Reply {
            result: Ok(()),
            refresh: vec![],
            removed: vec![],
            finished: false,
            progress: Some(Progress::Points(done, total)),
            history: None,
        });
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}
