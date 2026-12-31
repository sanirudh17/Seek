//! Asking any agent that speaks the Agent Client Protocol (ACP) one question.
//!
//! WHY: Claude Code and Codex can be started with their tools off; the others
//! have no such switch in common, but nearly all of them speak ACP over their
//! standard input and output. Seek offers them no files and no terminal,
//! refuses every permission they ask for, and stops one that starts to change
//! something or run a command.
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// Id, name, command and the arguments that start it as an ACP agent, as the
/// protocol's public registry lists them.
pub const AGENTS: &[(&str, &str, &str, &[&str])] = &[
    ("antigravity", "Antigravity", "agy", &["acp"]),
    ("opencode", "OpenCode", "opencode", &["acp"]),
    ("copilot", "GitHub Copilot", "copilot", &["--acp"]),
    ("cursor", "Cursor", "cursor-agent", &["acp"]),
    ("grok", "Grok Build", "grok", &["agent", "stdio"]),
    ("gemini", "Gemini CLI", "gemini", &["--acp"]),
    ("pi", "Pi", "pi-acp", &[]),
    ("amp", "Amp", "amp-acp", &[]),
    ("auggie", "Auggie", "auggie", &["--acp"]),
    ("autohand", "Autohand Code", "autohand", &["--acp"]),
    ("bob", "IBM Bob", "bob", &["acp"]),
    ("cline", "Cline", "cline", &["--acp"]),
    ("cortex", "Cortex Code", "cortex", &["acp", "serve"]),
    ("crow", "Crow", "crow-cli", &["acp"]),
    ("devin", "Devin", "devin", &["acp"]),
    ("dimcode", "DimCode", "dimcode", &["acp"]),
    ("dirac", "Dirac", "dirac", &["--acp"]),
    ("droid", "Factory Droid", "droid", &["exec", "--output-format", "acp-daemon"]),
    ("goose", "Goose", "goose", &["acp"]),
    ("junie", "Junie", "junie", &["--acp=true"]),
    ("kilo", "Kilo", "kilo", &["acp"]),
    ("kimi", "Kimi CLI", "kimi", &["acp"]),
    ("kiro", "Kiro", "kiro-cli", &["acp"]),
    ("mistral-vibe", "Mistral Vibe", "vibe-acp", &[]),
    ("muse", "Muse", "muse", &["acp"]),
    ("poolside", "Poolside", "pool", &["acp"]),
    ("qoder", "Qoder CLI", "qodercli", &["--acp"]),
    ("qwen", "Qwen Code", "qwen", &["--acp"]),
    ("stakpak", "Stakpak", "stakpak", &["acp"]),
    ("vtcode", "VT Code", "vtcode", &["acp"]),
];

/// Where a command is: on PATH, or where these agents' installers put it (a
/// Seek started at sign-in can hold an older PATH).
pub fn installed(command: &str) -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default();
    let roaming = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default();
    let mut folders: Vec<PathBuf> = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default();
    folders.extend([
        roaming.join("npm"),
        home.join(".local").join("bin"),
        home.join(".bun").join("bin"),
        home.join(format!(".{command}")).join("bin"),
        local.join(command).join("bin"),
    ]);
    // Only what Windows starts by itself; a .ps1 needs a shell.
    folders
        .iter()
        .flat_map(|folder| ["exe", "cmd", "bat"].map(|ext| folder.join(format!("{command}.{ext}"))))
        .find(|path| path.is_absolute() && path.is_file())
}

struct Client<'a> {
    name: &'a str,
    input: std::process::ChildStdin,
    lines: mpsc::Receiver<String>,
    next: u64,
    answer: String,
    /// Whether it may look something up on the web.
    web: bool,
    stop: &'a AtomicBool,
    deadline: Instant,
}

impl Client<'_> {
    fn send(&mut self, message: Value) -> Result<(), String> {
        writeln!(self.input, "{message}")
            .and_then(|_| self.input.flush())
            .map_err(|_| format!("{} closed before answering", self.name))
    }

    /// Sends a request and handles everything that arrives until its reply.
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next += 1;
        let id = self.next;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return Err("Stopped".into());
            }
            if Instant::now() >= self.deadline {
                return Err(format!("{} took too long to answer", self.name));
            }
            let line = match self.lines.recv_timeout(Duration::from_millis(60)) {
                Ok(line) => line,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(String::new()),
            };
            // Some agents also print plain text here.
            let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
            if message["method"].is_string() {
                self.heard(&message)?;
            } else if message["id"].as_u64() == Some(id) {
                return match message.get("error").filter(|e| !e.is_null()) {
                    Some(error) => Err(self.refusal(error)),
                    None => Ok(message["result"].clone()),
                };
            }
        }
    }

    fn refusal(&self, error: &Value) -> String {
        let text = error["message"].as_str().unwrap_or_default().trim();
        // -32000: the protocol's own "authentication required".
        if error["code"].as_i64() == Some(-32000) || text.to_lowercase().contains("auth") {
            return format!("{} isn't signed in. Open it once in a terminal and sign in.", self.name);
        }
        match text {
            "" => format!("{} could not answer", self.name),
            text => format!("{}: {}", self.name, text.chars().take(300).collect::<String>()),
        }
    }

    fn heard(&mut self, message: &Value) -> Result<(), String> {
        let update = &message["params"]["update"];
        match (message["method"].as_str().unwrap_or_default(), message.get("id")) {
            ("session/update", _) => match update["sessionUpdate"].as_str() {
                Some("agent_message_chunk") => {
                    if let Some(text) = update["content"]["text"].as_str()
                        && self.answer.len() < 4 * 1024 * 1024
                    {
                        self.answer.push_str(text);
                    }
                    Ok(())
                }
                Some("tool_call" | "tool_call_update") if changes(update) => {
                    Err(format!("{} tried to do something other than answer, so it was stopped", self.name))
                }
                _ => Ok(()),
            },
            ("session/request_permission", Some(id)) => {
                let wanted = if self.web && looks_up(&message["params"]["toolCall"]) { "allow_once" } else { "reject" };
                let chosen = message["params"]["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|o| o["kind"].as_str().is_some_and(|k| k.starts_with(wanted)))
                    .map(|o| o["optionId"].clone());
                let outcome = match chosen {
                    Some(option) => json!({"outcome": "selected", "optionId": option}),
                    None => json!({"outcome": "cancelled"}),
                };
                self.send(json!({"jsonrpc": "2.0", "id": id, "result": {"outcome": outcome}}))
            }
            (_, Some(id)) => self.send(json!({
                "jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "Not available"}
            })),
            _ => Ok(()),
        }
    }
}

/// A search of the web or a page read from it, and nothing on this PC.
fn looks_up(call: &Value) -> bool {
    match call["kind"].as_str() {
        Some("fetch") => true,
        // The title can hold the words searched for, so not just "web" in it.
        Some("search") => {
            let of = |key: &str| call[key].as_str().unwrap_or_default().to_lowercase();
            of("name").contains("web") || of("title").starts_with("web search") || of("title").ends_with("on web")
        }
        _ => false,
    }
}

/// A tool at work that changes something or runs a command. One that only
/// waits for permission is refused instead.
fn changes(update: &Value) -> bool {
    matches!(update["kind"].as_str(), Some("edit" | "delete" | "move" | "execute"))
        && matches!(update["status"].as_str(), Some("in_progress" | "completed"))
}

/// The agent's answer to `prompt`, run in the empty `folder`.
pub fn ask(
    name: &str,
    program: &Path,
    arguments: &[&str],
    folder: &Path,
    prompt: &str,
    with: &crate::agent_ask::With,
    stop: &AtomicBool,
    limit: Duration,
) -> Result<String, String> {
    let mut child = Command::new(program)
        .args(arguments)
        .current_dir(folder)
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Cannot start {name}: {e}"))?;
    // Ends the agent, and whatever it started, when this returns.
    let _job = crate::child_job::Job::of(&child).map_err(|e| {
        let _ = child.kill();
        e.to_string()
    })?;
    let output = child.stdout.take().unwrap();
    let mut errors = child.stderr.take().unwrap();
    let complaint = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = errors.by_ref().take(256 * 1024).read_to_end(&mut text);
        let _ = std::io::copy(&mut errors, &mut std::io::sink());
        String::from_utf8_lossy(&text).into_owned()
    });
    let (send, lines) = mpsc::channel();
    std::thread::spawn(move || {
        let mut output = BufReader::new(output);
        let mut line = Vec::new();
        loop {
            line.clear();
            match output.by_ref().take(16 * 1024 * 1024).read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => return,
                Ok(_) if send.send(String::from_utf8_lossy(&line).into_owned()).is_err() => return,
                Ok(_) => {}
            }
        }
    });
    let mut client = Client {
        name,
        input: child.stdin.take().unwrap(),
        lines,
        next: 0,
        answer: String::new(),
        web: with.web,
        stop,
        deadline: Instant::now() + limit,
    };
    let result = converse(&mut client, folder, prompt, with.pictures);
    let answer = std::mem::take(&mut client.answer);
    drop(client);
    let _ = child.kill();
    let _ = child.wait();
    match result {
        Ok(()) if !answer.trim().is_empty() => Ok(answer.trim().to_string()),
        Ok(()) => Err(format!("{name} gave no answer")),
        // It ended by itself: its last words say why.
        Err(reason) if reason.is_empty() => {
            let said = complaint.join().unwrap_or_default();
            let line = said.lines().rev().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
            Err(if line.is_empty() {
                format!("{name} closed before answering. Open it once in a terminal to check it is signed in.")
            } else {
                format!("{name}: {}", line.chars().take(300).collect::<String>())
            })
        }
        Err(reason) => Err(reason),
    }
}

fn converse(client: &mut Client, folder: &Path, prompt: &str, pictures: &[crate::about::Picture]) -> Result<(), String> {
    let agent = client.call(
        "initialize",
        json!({
            "protocolVersion": 1,
            "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false},
            "clientInfo": {"name": "seek", "title": "Seek", "version": env!("CARGO_PKG_VERSION")}
        }),
    )?;
    let session = client.call("session/new", json!({"cwd": folder.to_string_lossy(), "mcpServers": []}))?;
    let id = session["sessionId"].clone();
    // A mode that only talks, where the agent has one, else the one that asks
    // before it acts. Not a planning mode: those write the plan to a file.
    let modes: Vec<&str> =
        session["modes"]["availableModes"].as_array().into_iter().flatten().filter_map(|mode| mode["id"].as_str()).collect();
    let quiet = ["ask", "read-only", "readonly", "chat", "default"]
        .iter()
        .find_map(|wanted| {
            modes.iter().find(|mode| mode.rsplit(['#', '/']).next().is_some_and(|short| short.eq_ignore_ascii_case(wanted)))
        })
        .filter(|mode| session["modes"]["currentModeId"].as_str() != Some(**mode));
    if let Some(mode) = quiet {
        let _ = client.call("session/set_mode", json!({"sessionId": id, "modeId": mode}));
        if client.stop.load(Ordering::Relaxed) {
            return Err("Stopped".into());
        }
    }
    // What it said while starting is not the answer.
    client.answer.clear();
    let mut content = vec![json!({"type": "text", "text": prompt})];
    if agent["agentCapabilities"]["promptCapabilities"]["image"].as_bool() == Some(true) {
        content.extend(pictures.iter().map(|picture| {
            json!({"type": "image", "mimeType": "image/jpeg", "data": crate::about::base64(&picture.jpeg)})
        }));
    } else if !pictures.is_empty() {
        content.push(json!({"type": "text", "text": "The pictures could not be attached for you. Say so if the answer needs them."}));
    }
    client
        .call("session/prompt", json!({"sessionId": id, "prompt": content}))
        .map(|_| ())
}

/// The JSON object in an answer that may have words or a code fence around it.
pub fn object(answer: &str) -> Option<String> {
    let (start, end) = (answer.find('{')?, answer.rfind('}')?);
    let json = answer.get(start..=end)?;
    serde_json::from_str::<Value>(json).ok().map(|v| v.to_string())
}

#[cfg(test)]
mod tests {
    use super::{AGENTS, ask, changes, installed, looks_up, object};
    use serde_json::json;
    use std::{path::Path, sync::atomic::AtomicBool, time::Duration};
    #[test]
    fn only_work_that_changes_things_stops_an_agent() {
        assert!(changes(&json!({"kind": "execute", "status": "in_progress"})));
        assert!(changes(&json!({"kind": "edit", "status": "completed"})));
        assert!(!changes(&json!({"kind": "execute", "status": "pending"})));
        assert!(!changes(&json!({"kind": "read", "status": "in_progress"})));
        assert_eq!(object("Here:\n```json\n{\"names\": []}\n```").as_deref(), Some(r#"{"names":[]}"#));
        assert!(object("sorry").is_none());
        assert!(looks_up(&json!({"kind": "fetch"})) && looks_up(&json!({"kind": "search", "title": "Web search"})));
        assert!(!looks_up(&json!({"kind": "search", "title": "Search files for web"})) && !looks_up(&json!({"kind": "execute"})));
    }
    /// A small stand-in agent: asks for permission, must be refused, answers.
    #[test]
    fn an_agent_is_asked_refused_and_heard() {
        let folder = tempfile::tempdir().unwrap();
        let script = folder.path().join("agent.ps1");
        std::fs::write(&script, r#"
function Say($o){[Console]::Out.WriteLine(($o|ConvertTo-Json -Compress -Depth 9));[Console]::Out.Flush()}
'starting up'
while($null -ne ($l=[Console]::In.ReadLine())){ $m=$l|ConvertFrom-Json
 switch($m.method){
  'initialize'{Say @{jsonrpc='2.0';id=$m.id;result=@{protocolVersion=1}}}
  'session/new'{Say @{jsonrpc='2.0';id=$m.id;result=@{sessionId='s1'}}}
  'session/prompt'{
    Say @{jsonrpc='2.0';id=77;method='session/request_permission';params=@{options=@(@{optionId='yes';kind='allow_once'},@{optionId='no';kind='reject_once'})}}
    $r=[Console]::In.ReadLine()|ConvertFrom-Json
    foreach($t in 'Refused with ',$r.result.outcome.optionId){Say @{jsonrpc='2.0';method='session/update';params=@{update=@{sessionUpdate='agent_message_chunk';content=@{type='text';text=$t}}}}}
    Say @{jsonrpc='2.0';id=$m.id;result=@{stopReason='end_turn'}} } } }
"#).unwrap();
        let shell = Path::new(&std::env::var_os("SystemRoot").unwrap()).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        let script = script.to_string_lossy().into_owned();
        let arguments = ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script.as_str()];
        let answer = ask("Agent", &shell, &arguments, folder.path(), "Hello", &Default::default(), &AtomicBool::new(false), Duration::from_secs(30));
        assert_eq!(answer.as_deref(), Ok("Refused with no"));
    }
    /// The agents really on this PC, with a harmless question.
    #[test]
    #[ignore = "asks the agents installed here"]
    fn installed_agents_answer() {
        for (_, name, command, arguments) in AGENTS {
            let Some(program) = installed(command) else { continue };
            let folder = tempfile::tempdir().unwrap();
            let started = std::time::Instant::now();
            let answer = ask(name, &program, arguments, folder.path(), "Reply with the single word: ready", &Default::default(), &AtomicBool::new(false), Duration::from_secs(50));
            println!("{name}: {answer:?} after {} ms", started.elapsed().as_millis());
        }
    }
}
