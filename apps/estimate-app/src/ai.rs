//! The assistant: Claude Code, in a terminal window of its own, working on the open takeoff.
//!
//! The window serves the takeoff's tools as an MCP server on a local socket. Claude Code
//! starts this same program with [`BRIDGE_FLAG`] as its tool server; that copy only passes
//! messages between Claude Code and the socket ([`bridge`]). Every tool call is carried out on
//! the window's own thread, through the same edits a click makes, so each can be undone.
//!
//! Claude Code signs in for itself, with a Claude subscription or an API key: nothing of that
//! passes through here.

use crate::theme::ActionUi;
use std::{
    collections::{HashSet, VecDeque},
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
    time::Duration,
};

use egui::{Color32, RichText};
use serde_json::{Value, json};

use crate::{App, FoundSymbol, ai_tools};

/// The argument that makes the program a tool bridge instead of a window.
pub const BRIDGE_FLAG: &str = "--mcp-bridge";
/// Where the bridge finds the window: set by the configuration Claude Code is started with.
const PORT_VAR: &str = "STUBUP_MCP_PORT";
const TOKEN_VAR: &str = "STUBUP_MCP_TOKEN";
/// The name Claude Code knows the tools under: `mcp__stubup__…`.
pub const SERVER: &str = "stubup";
/// How long a tool may take before its caller is told it failed.
const TOOL_TIMEOUT: Duration = Duration::from_secs(600);
/// How long a connection has to show it is a bridge before the window hangs up.
const GREETING_TIMEOUT: Duration = Duration::from_secs(5);
/// The longest line a connection may send before it has given the token.
const GREETING_LIMIT: u64 = 256;
/// The longest message a bridge may send once it has: far more than any tool call needs.
const MESSAGE_LIMIT: u64 = 16 * 1024 * 1024;
/// The most lines kept in the panel's list of what was done.
const LOG_LIMIT: usize = 300;

/// What Claude is told about the tools, with the tool list.
const INSTRUCTIONS: &str = "\
These tools work on the quantity takeoff open in StubUp, a program for counting symbols and \
measuring runs on PDF construction drawings. The user is watching the same takeoff in StubUp's \
window; every change you make appears there and can be undone there with Ctrl+Z.

Coordinates are display points: 1/72 inch, origin at the top-left corner of the sheet, x to the \
right and y down. A rectangle is [x0, y0, x1, y1]. view_sheet draws a numbered grid in these \
units; read positions off it, and zoom in with `rect` before relying on a position. Positions \
read from a picture are approximate: take exact ones from find_lines, sheet_text and \
find_symbols whenever you can.

Start with get_takeoff to see the sheets and what is already taken off.

Reading a drawing: a CAD-exported PDF holds the drawing as geometry, and the read_ tools give \
it to you exactly, which a picture cannot. sheet_info says whether a sheet is vector or a scan \
and lists its line styles; read_blocks says whether the PDF kept symbols as blocks (then a \
block's placements are an exact count) and its layers; read_shapes lists the symbol-sized \
pieces of linework and how many are alike; read_vectors gives the lines in a box point by \
point with their styles; read_tags gives every tag with where it is written; read_grid names \
the column lines; what_is_at tells you what a point is on; try_symbol shows what a box would \
match before you count it. Use a picture to understand a sheet and to check your work, and \
these to get positions and counts right. On a scan there is no geometry: only view_sheet and \
marks by hand work there.

Finding symbols: call find_symbols, which lists the shapes that repeat with a picture of each. \
Decide what each one is from the picture, from the legend if a sheet has one, and by looking at \
an example in place with view_sheet. Add the ones that are things to count (devices, fixtures, \
equipment) with add_symbols, named for what they are. Leave out lettering, arrowheads, north \
arrows, door swings and the like unless asked. A symbol that occurs once, or that find_symbols \
missed, is counted with count_symbol and a tight box around one copy on a plan (not in the \
legend: a legend's symbol is often a different size).

Conduit and other runs: look at sheet_info for the line styles and at the sheet to see how runs \
are drawn. trace_run follows the connected linework under a point, or takes a whole line style; \
measure_run adds a run through points you give, snapped onto the linework. Put each size or \
type in a length item of its own, named as an estimator would (\"3/4 in EMT\").

Scale: sheet_info gives the scales written on the sheet. A sheet can carry several (details, \
a key plan): use the one for the main plan, and say so when unsure. Where a scale bar or a \
dimension is drawn, calibrate between two exact points (from find_lines) is more reliable than \
a note, since a PDF may have been printed at another size. Never guess a scale.

Cut lines: the part of a sheet to take off usually ends at match lines, at the drawing's border \
and at the title block, and legends, schedules, notes and details are not plan. Find them with \
find_lines (long lines; match lines are often heavy and dashed) and sheet_text (\"MATCH LINE\", \
\"SEE SHEET\"), check with view_sheet, and mark what lies outside with add_region: \"exclude\" \
boxes over what is not to be counted, or one \"only\" box around the plan when that is simpler. \
Regions are rectangles and apply to found symbols and tags.

Counting by hand: where the matcher misses copies or counts look-alikes, first try \
set_symbol_options (tolerance, rotation, max_clutter). What it still gets wrong, correct with \
add_marks and remove_marks; for something that is not a repeating symbol at all, make a count \
with new_item and mark each one with add_marks. Look at the result with view_sheet: a mark is \
a box in the item's colour. Name items as an estimator would with update_item.

Estimates: quantities gives everything taken off as CSV, with lengths to order (set_length_extras \
adds conductors, drops and waste) and a breakdown by zone. Build an estimate from that, not from \
your own running totals. Before pricing, check that every sheet has a scale (lengths and areas \
on a sheet without one are left out of totals) and say what is not in the takeoff. Prices, \
labour units and markups are not in StubUp: take them from the user or their files, and never \
invent them. export_csv and export_marked_pdf write the quantities and the marked-up drawings \
for the estimate's backup; save_takeoff saves the takeoff itself.

Work on what was asked, sheet by sheet, and check a result by looking at it (view_sheet shows \
the takeoff drawn on the sheet). Say plainly what you did, what you were unsure of and what \
you left for the user: an estimate is priced from these quantities.";

/// One line of the panel's list: a tool Claude called.
pub struct Entry {
    seq: u64,
    /// The tool and what it was asked, briefly.
    pub what: String,
    /// How it went: `None` while it runs.
    pub done: Option<Result<String, String>>,
}

/// What a tool sends back.
pub struct Reply {
    pub content: Vec<Value>,
    pub error: bool,
}

impl Reply {
    pub fn text(text: impl Into<String>) -> Reply {
        Reply {
            content: vec![json!({"type": "text", "text": text.into()})],
            error: false,
        }
    }

    pub fn fail(text: impl Into<String>) -> Reply {
        Reply {
            error: true,
            ..Reply::text(text)
        }
    }

    /// A PNG picture and a note about it.
    pub fn picture(png: &[u8], note: impl Into<String>) -> Reply {
        Reply {
            content: vec![
                json!({"type": "image", "data": crate::ai_image::base64(png), "mimeType": "image/png"}),
                json!({"type": "text", "text": note.into()}),
            ],
            error: false,
        }
    }

    /// The first line of its text, for the panel.
    fn brief(&self) -> String {
        let text = self
            .content
            .iter()
            .find_map(|c| c.get("text").and_then(Value::as_str))
            .unwrap_or("done");
        let line = text.lines().next().unwrap_or_default();
        let mut brief: String = line.chars().take(120).collect();
        if line.chars().count() > 120 {
            brief.push('…');
        }
        brief
    }
}

/// A tool call waiting for its answer.
pub struct Call {
    pub name: String,
    pub args: Value,
    seq: u64,
    reply: Sender<Reply>,
    events: Sender<Event>,
    ctx: Option<egui::Context>,
}

impl Call {
    /// Send the tool's result back to Claude and note it in the panel.
    pub fn answer(self, reply: Reply) {
        let brief = reply.brief();
        let done = if reply.error { Err(brief) } else { Ok(brief) };
        let _ = self.events.send(Event::Answered(self.seq, done));
        let _ = self.reply.send(reply);
        if let Some(ctx) = &self.ctx {
            ctx.request_repaint();
        }
    }
}

/// What the server's threads tell the window.
enum Event {
    Connected,
    Disconnected,
    Call(Call),
    Answered(u64, Result<String, String>),
}

/// A tool call that waits for background work in the app (a count to finish).
pub(crate) struct Pending {
    pub ready: Box<dyn Fn(&App) -> bool>,
    pub finish: Box<dyn FnOnce(&mut App) -> Reply>,
    pub call: Call,
}

/// The local socket the tools are served on.
struct Server {
    port: u16,
    token: String,
}

pub struct Assistant {
    /// Whether the panel is shown.
    pub open: bool,
    server: Option<Server>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    /// Claude Code sessions connected now.
    connections: usize,
    /// The tools called, oldest first.
    pub log: Vec<Entry>,
    /// Why Claude could not be started, if it could not.
    pub problem: Option<String>,
    /// How connecting Claude Code went, once tried.
    pub note: Option<String>,
    /// This window left a notice of how to reach it, to take away when it closes.
    announced: bool,
    /// The folder of this run's own the files Claude Code is started with are in, once made:
    /// taken away when the window closes.
    run_dir: Option<PathBuf>,
    /// The command that starts Claude with the tools, once the server runs.
    pub command: Option<String>,
    /// The repeated symbols find_symbols last listed, for add_symbols.
    pub(crate) found: Vec<FoundSymbol>,
    /// Sheets that last search left out as too large to search together: symbols added from
    /// it are counted on them afterwards.
    pub(crate) found_left_out: Vec<u64>,
    pub(crate) pending: Vec<Pending>,
    /// Pages read for tools, kept for the next call: the drawing and page each is of.
    pub(crate) pages: VecDeque<((PathBuf, usize), ai_tools::ToolPage)>,
    /// Files the tools wrote in this session. Only these may be written over again: anything
    /// else already there is the user's, and text in a drawing must not get Claude to replace it.
    pub(crate) written: HashSet<PathBuf>,
}

impl Default for Assistant {
    fn default() -> Self {
        Self::new()
    }
}

impl Assistant {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Assistant {
            open: false,
            server: None,
            tx,
            rx,
            connections: 0,
            log: Vec::new(),
            problem: None,
            note: None,
            announced: false,
            run_dir: None,
            command: None,
            found: Vec::new(),
            found_left_out: Vec::new(),
            pending: Vec::new(),
            pages: VecDeque::new(),
            written: HashSet::new(),
        }
    }

    /// Whether a Claude Code session is connected to the tools.
    pub fn connected(&self) -> bool {
        self.connections > 0
    }

    /// Start serving the tools, if not serving yet. Returns the port and the token a bridge
    /// must give.
    pub fn serve(&mut self, ctx: Option<egui::Context>) -> Result<(u16, String), String> {
        if let Some(s) = &self.server {
            return Ok((s.port, s.token.clone()));
        }
        // Only this computer can connect, and only with the token.
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let token = token();
        let (tx, secret) = (self.tx.clone(), token.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (tx, secret, ctx) = (tx.clone(), secret.clone(), ctx.clone());
                std::thread::spawn(move || {
                    let _ = connection(stream, &secret, &tx, &ctx);
                });
            }
        });
        self.server = Some(Server {
            port,
            token: token.clone(),
        });
        Ok((port, token))
    }
}

impl Assistant {
    /// Serve the tools and leave the notice that lets any Claude Code session on this
    /// computer, for this user, find this window. Called once when the window opens.
    pub fn announce(&mut self, ctx: Option<egui::Context>) {
        let Ok((port, token)) = self.serve(ctx) else {
            return;
        };
        let Some(path) = notice_path() else {
            return;
        };
        if own_folder().is_err() {
            return;
        }
        let notice = json!({"port": port, "token": token, "pid": std::process::id()});
        self.announced = std::fs::write(&path, notice.to_string()).is_ok();
    }
}

impl Drop for Assistant {
    fn drop(&mut self) {
        // The files Claude Code was started with hold the token: not left behind.
        if let Some(dir) = self.run_dir.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
        // Take the notice away, unless a window opened since has put its own there.
        if !self.announced {
            return;
        }
        let (Some(path), Some(server)) = (notice_path(), &self.server) else {
            return;
        };
        let ours = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .is_some_and(|n| n.get("port").and_then(Value::as_u64) == Some(u64::from(server.port)));
        if ours {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// A token that can't be guessed, from the standard library's randomly keyed hasher.
fn token() -> String {
    use std::hash::{BuildHasher, Hasher};
    (0..4)
        .map(|i| {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u64(i);
            format!("{:016x}", h.finish())
        })
        .collect()
}

/// A one-off number for the bridge to challenge the window with.
fn nonce() -> String {
    token()[..32].to_string()
}

/// What only a window that knows `token` can answer to `nonce`: a keyed hash of the two, 128
/// bits as hex. The standard library's `DefaultHasher` is the same in the window and in the
/// bridge, which are the same program.
pub fn proof(token: &str, nonce: &str) -> String {
    use std::hash::Hasher;
    (1u8..=2)
        .map(|half| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            h.write(b"stubup proof ");
            h.write_u8(half);
            h.write(token.as_bytes());
            h.write_u8(0);
            h.write(nonce.as_bytes());
            format!("{:016x}", h.finish())
        })
        .collect()
}

/// Read one line of at most `limit` bytes, without its line break. `None` at the end of the
/// stream, or if the line is longer than that: the connection is then not worth reading on.
fn read_line(reader: &mut impl BufRead, limit: u64) -> std::io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    reader
        .by_ref()
        .take(limit + 1)
        .read_until(b'\n', &mut line)?;
    if line.last() == Some(&b'\n') {
        line.pop();
    } else if line.is_empty() || line.len() as u64 > limit {
        return Ok(None);
    }
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    Ok(Some(line))
}

/// Serve one bridge. It first says `hello <nonce>` and is answered with [`proof`], so that it
/// knows this is the window before it gives the token; its next line must be the token, then
/// one JSON-RPC message per line. Until it has given the token it has a few seconds and a few
/// hundred bytes; after that, a message may not be larger than [`MESSAGE_LIMIT`].
fn connection(
    stream: TcpStream,
    token: &str,
    tx: &Sender<Event>,
    ctx: &Option<egui::Context>,
) -> std::io::Result<()> {
    let mut out = stream.try_clone()?;
    stream.set_read_timeout(Some(GREETING_TIMEOUT))?;
    let mut reader = BufReader::new(stream);
    let Some(hello) = read_line(&mut reader, GREETING_LIMIT)? else {
        return Ok(());
    };
    let Some(nonce) = std::str::from_utf8(&hello)
        .ok()
        .and_then(|h| h.strip_prefix("hello "))
    else {
        return Ok(());
    };
    writeln!(out, "{}", proof(token, nonce.trim()))?;
    out.flush()?;
    let given = read_line(&mut reader, GREETING_LIMIT)?;
    if given.as_deref().map(<[u8]>::trim_ascii) != Some(token.as_bytes()) {
        return Ok(());
    }
    reader.get_ref().set_read_timeout(None)?;
    let wake = || {
        if let Some(ctx) = ctx {
            ctx.request_repaint();
        }
    };
    let _ = tx.send(Event::Connected);
    wake();
    let mut seq = 0;
    let served = (|| {
        while let Some(line) = read_line(&mut reader, MESSAGE_LIMIT)? {
            let Ok(message) = serde_json::from_slice::<Value>(&line) else {
                continue;
            };
            seq += 1;
            if let Some(response) = respond(&message, seq, tx, ctx) {
                writeln!(out, "{response}")?;
                out.flush()?;
            }
        }
        Ok(())
    })();
    let _ = tx.send(Event::Disconnected);
    wake();
    served
}

/// The answer to an MCP message that needs nothing from the window: who this is, and what
/// tools there are. `None` for anything else.
fn standing(method: &str, params: &Value) -> Option<Value> {
    Some(match method {
        "initialize" => json!({
            "protocolVersion": params.get("protocolVersion").and_then(Value::as_str).unwrap_or("2025-06-18"),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "StubUp", "version": env!("CARGO_PKG_VERSION")},
            "instructions": INSTRUCTIONS,
        }),
        "ping" => json!({}),
        "tools/list" => json!({"tools": ai_tools::definitions()}),
        _ => return None,
    })
}

fn unknown(id: Value, method: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": -32601, "message": format!("unknown method {method}")},
    })
}

/// Answer one MCP message. A notification has no answer.
fn respond(
    message: &Value,
    seq: u64,
    tx: &Sender<Event>,
    ctx: &Option<egui::Context>,
) -> Option<Value> {
    let id = message.get("id")?.clone();
    let method = message.get("method")?.as_str()?;
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "tools/call" => {
            let (reply_tx, reply_rx) = channel();
            let call = Call {
                name: params
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                args: params.get("arguments").cloned().unwrap_or(json!({})),
                // Told apart from other connections' calls by this connection's thread.
                seq: seq ^ (thread_number() << 32),
                reply: reply_tx,
                events: tx.clone(),
                ctx: ctx.clone(),
            };
            let sent = tx.send(Event::Call(call)).is_ok();
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
            let reply = if sent {
                reply_rx.recv_timeout(TOOL_TIMEOUT).unwrap_or_else(|_| {
                    Reply::fail("StubUp did not answer: the window may be closed or busy.")
                })
            } else {
                Reply::fail("StubUp's window is closed.")
            };
            json!({"content": reply.content, "isError": reply.error})
        }
        _ => match standing(method, &params) {
            Some(result) => result,
            None => return Some(unknown(id, method)),
        },
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

/// A number for the thread this runs on, to tell connections apart.
fn thread_number() -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    std::thread::current().id().hash(&mut h);
    h.finish() & 0x7fff_ffff
}

/// Where a running window says how to reach it: `~/.stubup/mcp.json`, holding its port and
/// token. A bridge that was not handed them by the window reads them here, so a Claude Code
/// session started anywhere finds the takeoff that is open.
fn notice_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    Some(PathBuf::from(home).join(".stubup").join("mcp.json"))
}

/// `~/.stubup`, made if it is not there, for this user only: what is kept there holds the token.
fn own_folder() -> Result<PathBuf, String> {
    let dir = notice_path()
        .as_deref()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .ok_or("There is no home folder to keep StubUp's files for Claude Code in: set HOME.")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    Ok(dir)
}

/// The port and token of the window to talk to: from the environment if the window started
/// this session itself, else from the notice a running window leaves.
fn window() -> Option<(u16, String)> {
    if let (Ok(port), Ok(token)) = (std::env::var(PORT_VAR), std::env::var(TOKEN_VAR)) {
        return Some((port.parse().ok()?, token));
    }
    let notice: Value = serde_json::from_slice(&std::fs::read(notice_path()?).ok()?).ok()?;
    let port = u16::try_from(notice.get("port")?.as_u64()?).ok()?;
    Some((port, notice.get("token")?.as_str()?.to_string()))
}

/// A bridge's connection to the window.
struct Link {
    out: TcpStream,
    lines: std::io::Lines<BufReader<TcpStream>>,
}

impl Link {
    /// Connect to the window. The port may be from a notice left by a window that has gone,
    /// and something else may listen there now: the window must answer the challenge with the
    /// [`proof`] that it knows the token before the token is sent.
    fn open() -> Option<Link> {
        let (port, token) = window()?;
        let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        let mut out = TcpStream::connect_timeout(&address, Duration::from_secs(2)).ok()?;
        out.set_read_timeout(Some(GREETING_TIMEOUT)).ok()?;
        let nonce = nonce();
        writeln!(out, "hello {nonce}").ok()?;
        out.flush().ok()?;
        let mut reader = BufReader::new(out.try_clone().ok()?);
        let answer = read_line(&mut reader, GREETING_LIMIT).ok()??;
        if answer.trim_ascii() != proof(&token, &nonce).as_bytes() {
            return None;
        }
        writeln!(out, "{token}").ok()?;
        out.flush().ok()?;
        // A tool may take minutes: from here on its answer is waited for.
        out.set_read_timeout(None).ok()?;
        Some(Link {
            out,
            lines: reader.lines(),
        })
    }

    /// Whether the window is still at the other end: it has not hung up.
    fn alive(&self) -> bool {
        if self.out.set_nonblocking(true).is_err() {
            return false;
        }
        let open = match self.out.peek(&mut [0u8; 1]) {
            Ok(0) => false,
            Ok(_) => true,
            Err(e) => e.kind() == std::io::ErrorKind::WouldBlock,
        };
        self.out.set_nonblocking(false).is_ok() && open
    }

    /// Send a message, and wait for its answer if it has one.
    fn pass(&mut self, line: &str, answered: bool) -> Option<String> {
        writeln!(self.out, "{line}").ok()?;
        self.out.flush().ok()?;
        if answered {
            self.lines.next()?.ok()
        } else {
            Some(String::new())
        }
    }
}

/// What a bridge says for a tool when there is no window to do it.
const NOT_OPEN: &str = "StubUp is not open, so there is no takeoff to work on. Ask the user to start StubUp (estimate-app) and open their takeoff or add their drawings, then try again. If it is open, it is an older version: this needs the same version of StubUp for the window and for the tools (0.1.0-alpha.12 or later): choose Connect Claude Code in its Claude panel again.";

/// Run as Claude Code's tool server: pass each message to the window and its answer back.
/// While no window is open the bridge still says what the tools are, and answers a call by
/// saying StubUp is not open; it looks for a window again on every message, so the tools
/// start working when one is opened, without Claude Code being restarted.
pub fn bridge() -> std::io::Result<()> {
    let mut link: Option<Link> = None;
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let id = message.get("id").cloned();
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let answered = id.is_some() && !method.is_empty();
        // A window that has gone (closed, or closed and opened again) is looked for afresh.
        if link.as_ref().is_some_and(|l| !l.alive()) {
            link = None;
        }
        if link.is_none() {
            link = Link::open();
        }
        let passed = link.as_mut().and_then(|l| l.pass(&line, answered));
        if passed.is_none() {
            link = None;
        }
        let answer = match (passed, id) {
            (Some(answer), _) if answered => answer,
            (None, Some(id)) if answered => {
                let params = message.get("params").cloned().unwrap_or(Value::Null);
                let result = match method {
                    "tools/call" => Some(json!({
                        "content": [{"type": "text", "text": NOT_OPEN}],
                        "isError": true,
                    })),
                    _ => standing(method, &params),
                };
                match result {
                    Some(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
                    None => unknown(id, method),
                }
                .to_string()
            }
            _ => continue,
        };
        writeln!(out, "{answer}")?;
        out.flush()?;
    }
    Ok(())
}

/// Take in what the server's threads sent, and run the tools called. Called every frame.
pub(crate) fn poll(app: &mut App) {
    let events: Vec<Event> = app.ai.rx.try_iter().collect();
    for event in events {
        match event {
            Event::Connected => app.ai.connections += 1,
            Event::Disconnected => app.ai.connections = app.ai.connections.saturating_sub(1),
            Event::Answered(seq, done) => {
                if let Some(e) = app.ai.log.iter_mut().rev().find(|e| e.seq == seq) {
                    e.done = Some(done);
                }
            }
            Event::Call(call) => {
                app.ai.log.push(Entry {
                    seq: call.seq,
                    what: ai_tools::describe(&call.name, &call.args),
                    done: None,
                });
                if app.ai.log.len() > LOG_LIMIT {
                    app.ai.log.remove(0);
                }
                ai_tools::call(app, call);
            }
        }
    }
    // Calls waiting on the app's own background work.
    let mut waiting = std::mem::take(&mut app.ai.pending);
    let mut i = 0;
    while i < waiting.len() {
        if (waiting[i].ready)(app) {
            let p = waiting.remove(i);
            let reply = (p.finish)(app);
            p.call.answer(reply);
        } else {
            i += 1;
        }
    }
    waiting.append(&mut app.ai.pending);
    app.ai.pending = waiting;
}

// ---- starting Claude Code ----

/// A folder of this run's own for the files Claude Code is started with: `~/.stubup/run-<pid>`.
/// The configuration in it holds the token, and the script in it is run, so it is made inside
/// the user's own folder, not the shared temporary one where another user could make it first.
fn scratch() -> Result<PathBuf, String> {
    let dir = own_folder()?.join(format!("run-{}", std::process::id()));
    let failed = |e: std::io::Error| format!("{}: {e}", dir.display());
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(&dir) {
        Ok(()) => {}
        // Left by an earlier run that had the same process number: used again if it is a
        // folder (not a link to somewhere else).
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let meta = std::fs::symlink_metadata(&dir).map_err(failed)?;
            if !meta.is_dir() {
                return Err(format!(
                    "{} is there and is not a folder: remove it and try again.",
                    dir.display()
                ));
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
                    .map_err(failed)?;
            }
        }
        Err(e) => return Err(failed(e)),
    }
    Ok(dir)
}

/// Write a file that only this user may read (and run, with `run`), replacing any left there.
fn write_private(path: &Path, text: &str, run: bool) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("{}: {e}", path.display());
    #[cfg(not(unix))]
    let _ = run;
    // Made afresh, so a file or link already there can't keep its own permissions.
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(failed(e)),
        _ => {}
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(if run { 0o700 } else { 0o600 });
    }
    let mut file = options.open(path).map_err(failed)?;
    file.write_all(text.as_bytes()).map_err(failed)
}

/// Write the MCP configuration that points Claude Code at this window into `dir`. Returns its
/// path.
fn write_config(dir: &Path, port: u16, token: &str) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let config = json!({"mcpServers": {SERVER: {
        "command": exe,
        "args": [BRIDGE_FLAG],
        "env": {PORT_VAR: port.to_string(), TOKEN_VAR: token},
    }}});
    let path = dir.join("mcp.json");
    write_private(&path, &config.to_string(), false)?;
    Ok(path)
}

/// `text` as one word of a POSIX shell command.
fn sh_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// The folder Claude Code is started in: the takeoff's once it has been saved there in this
/// session, else the user's home folder. Never a drawing's folder, nor that of a takeoff only
/// opened: a received bid package can carry its own CLAUDE.md or .claude settings beside
/// takeoff.json, and Claude Code would follow them.
fn work_dir(app: &App) -> PathBuf {
    let home = || {
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .filter(|d| d.is_dir())
            .unwrap_or_else(std::env::temp_dir)
    };
    app.job_path
        .as_deref()
        .filter(|_| app.saved_here)
        .and_then(Path::parent)
        .filter(|d| d.is_dir())
        .map_or_else(home, Path::to_path_buf)
}

/// Serve the tools and work out the command that starts Claude Code with them.
fn prepare(app: &mut App) -> Result<PathBuf, String> {
    let (port, token) = app.ai.serve(app.ctx.clone())?;
    let dir = scratch()?;
    app.ai.run_dir = Some(dir.clone());
    let config = write_config(&dir, port, &token)?;
    let shown = config.display().to_string();
    app.ai.command = Some(format!(
        "claude --mcp-config {} --allowedTools mcp__{SERVER}",
        if cfg!(windows) {
            format!("\"{shown}\"")
        } else {
            sh_quote(&shown)
        }
    ));
    Ok(config)
}

/// Open a terminal window running Claude Code with the takeoff's tools, optionally with a
/// first request already typed.
pub fn launch(app: &mut App, prompt: Option<&str>) {
    let started = prepare(app).and_then(|config| {
        let dir = work_dir(app);
        open_terminal(&config, &dir, prompt)
    });
    app.ai.problem = started.err();
    if app.ai.problem.is_none() {
        app.status = "Claude Code is starting in a window of its own.".to_string();
    }
}

/// The shell script a terminal runs: go to the takeoff's folder and start Claude Code with
/// the tools, saying so if it is not installed or stops with an error.
#[cfg(not(windows))]
fn script_text(claude: &str, config: &Path, dir: &Path, prompt: Option<&str>) -> String {
    format!(
        "#!/bin/sh\n\
         cd {dir} 2>/dev/null\n\
         if ! command -v {claude} >/dev/null 2>&1; then\n\
         \x20 echo 'Claude Code is not installed, or not on the PATH.'\n\
         \x20 echo 'Install it from https://claude.com/claude-code and choose Open Claude again.'\n\
         \x20 printf 'Press Enter to close. '; read _\n\
         \x20 exit 1\n\
         fi\n\
         {claude} --mcp-config {config} --allowedTools mcp__{SERVER}{prompt}\n\
         status=$?\n\
         if [ $status -ne 0 ]; then printf 'Claude Code stopped (%s). Press Enter to close. ' $status; read _; fi\n",
        dir = sh_quote(&dir.display().to_string()),
        claude = sh_quote(claude),
        config = sh_quote(&config.display().to_string()),
        // After `--`, so the request is not taken for another tool name.
        prompt = prompt.map_or(String::new(), |p| format!(" -- {}", sh_quote(p))),
    )
}

#[cfg(not(windows))]
fn open_terminal(config: &Path, dir: &Path, prompt: Option<&str>) -> Result<(), String> {
    use std::process::{Command, Stdio};
    // Found in none of the usual places, the name alone is left for the terminal's own shell,
    // which knows the user's PATH.
    let claude = std::env::var("STUBUP_CLAUDE").unwrap_or_else(|_| {
        crate::ai_find::find().map_or_else(|| "claude".to_string(), |p| p.display().to_string())
    });
    // Beside the configuration, in this run's own folder.
    let script = config
        .parent()
        .ok_or("The configuration has no folder.")?
        .join(if cfg!(target_os = "macos") {
            // The kind of file Terminal runs, whatever else is set to open scripts.
            "claude.command"
        } else {
            "claude.sh"
        });
    write_private(&script, &script_text(&claude, config, dir, prompt), true)?;
    // Each terminal and the arguments it wants before the command to run.
    let mut terminals: Vec<(String, Vec<&str>)> = Vec::new();
    if cfg!(target_os = "macos") {
        return Command::new("open")
            .args(["-a", "Terminal"])
            .arg(&script)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Couldn't open Terminal: {e}"));
    }
    if let Ok(t) = std::env::var("TERMINAL")
        && !t.trim().is_empty()
    {
        terminals.push((t, vec!["-e"]));
    }
    for (name, before) in [
        ("x-terminal-emulator", vec!["-e"]),
        ("kitty", vec![]),
        ("ghostty", vec!["-e"]),
        ("alacritty", vec!["-e"]),
        ("foot", vec![]),
        ("wezterm", vec!["start", "--"]),
        ("konsole", vec!["-e"]),
        ("gnome-terminal", vec!["--"]),
        ("ptyxis", vec!["--"]),
        ("kgx", vec!["-e"]),
        ("xfce4-terminal", vec!["-x"]),
        ("xterm", vec!["-e"]),
    ] {
        terminals.push((name.to_string(), before));
    }
    for (terminal, before) in terminals {
        let spawned = Command::new(&terminal)
            .args(before)
            .arg("sh")
            .arg(&script)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if spawned.is_ok() {
            return Ok(());
        }
    }
    Err("No terminal program was found to run Claude Code in. Set the TERMINAL environment variable to yours, or copy the command below into a terminal.".to_string())
}

#[cfg(windows)]
fn open_terminal(config: &Path, dir: &Path, prompt: Option<&str>) -> Result<(), String> {
    use std::process::Command;
    let claude = std::env::var("STUBUP_CLAUDE").unwrap_or_else(|_| "claude".to_string());
    let script = config
        .parent()
        .ok_or("The configuration has no folder.")?
        .join("claude.cmd");
    // A request with a double quote in it can't be passed on a cmd line: left for typing.
    let prompt = prompt
        .filter(|p| !p.contains(['"', '%', '\n']))
        .map_or(String::new(), |p| format!(" -- \"{p}\""));
    // In a .cmd file `%` starts a variable even inside quotes: doubled, it is a plain `%`.
    // `pushd`, unlike `cd`, also goes to a folder on a network share (\\server\share).
    let cmd = |text: &str| text.replace('%', "%%");
    let text = format!(
        "@echo off\r\npushd \"{}\"\r\n\"{}\" --mcp-config \"{}\" --allowedTools mcp__{SERVER}{prompt}\r\nif errorlevel 1 pause\r\n",
        cmd(&dir.display().to_string()),
        cmd(&claude),
        cmd(&config.display().to_string()),
    );
    write_private(&script, &text, true)?;
    Command::new("cmd")
        .args(["/C", "start", "StubUp - Claude Code", "cmd", "/C"])
        .arg(&script)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Couldn't open a terminal window: {e}"))
}

/// Tell Claude Code about the tools for good: register this program as a tool server for
/// the user, so that every Claude Code session has the takeoff's tools while StubUp is open.
/// Runs `claude mcp add` in the background; how it went is shown in the panel.
pub fn connect(app: &mut App) {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => {
            app.ai.note = Some(format!("Couldn't find this program's own file: {e}"));
            return;
        }
    };
    // A Mac runs an app that was downloaded and not yet moved from a copy in a place of its
    // own, gone when the app is closed: Claude Code could not start it from there later.
    if cfg!(target_os = "macos")
        && exe
            .components()
            .any(|c| c.as_os_str() == "AppTranslocation")
    {
        app.ai.note = Some(
            "Move StubUp to the Applications folder with Finder and open it from there, then try again."
                .to_string(),
        );
        return;
    }
    app.ai.note = Some("Connecting…".to_string());
    let (tx, ctx) = (app.tx.clone(), app.ctx.clone());
    std::thread::spawn(move || {
        let note = register(&exe);
        let _ = tx.send(crate::Msg::Ai(Box::new(move |app: &mut App| {
            app.ai.note = Some(note);
        })));
        if let Some(ctx) = ctx {
            ctx.request_repaint();
        }
    });
}

/// Run Claude Code's own command that adds a tool server for the user.
fn register(exe: &Path) -> String {
    use std::process::{Command, Stdio};
    let named = std::env::var("STUBUP_CLAUDE").ok();
    #[cfg(unix)]
    let named = named.or_else(|| Some(crate::ai_find::find_or_ask()?.display().to_string()));
    let programs: Vec<&str> = match &named {
        Some(name) => vec![name.as_str()],
        None if cfg!(windows) => vec!["claude", "claude.exe", "claude.cmd"],
        None => vec!["claude"],
    };
    for program in programs {
        let run = |args: &[&str]| {
            let mut command = Command::new(program);
            command.args(args).stdin(Stdio::null());
            #[cfg(unix)]
            if let Some(path) = crate::ai_find::path_for(Path::new(program)) {
                command.env("PATH", path);
            }
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                // No console window flashing up beside StubUp.
                command.creation_flags(0x0800_0000);
            }
            command
        };
        // An earlier registration (of a copy of StubUp somewhere else) is replaced.
        let Ok(_) = run(&["mcp", "remove", "--scope", "user", SERVER]).output() else {
            continue;
        };
        let added = run(&["mcp", "add", "--scope", "user", SERVER, "--"])
            .arg(exe)
            .arg(BRIDGE_FLAG)
            .output();
        return match added {
            Ok(out) if out.status.success() => "Connected. Every Claude Code session you start from now on has this takeoff's tools while StubUp is open.".to_string(),
            Ok(out) => format!(
                "Claude Code would not add the tools: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ),
            Err(e) => format!("Couldn't run Claude Code: {e}"),
        };
    }
    "Claude Code is not installed, or not on the PATH. Install it from https://claude.com/claude-code, then try again.".to_string()
}

// ---- the panel ----

/// Requests the panel offers, each started in a new Claude window: label, hint, request.
const REQUESTS: [(&str, &str, &str); 4] = [
    (
        "Find symbols",
        "Find the symbols on the drawings and add the ones to count, named for what they are",
        "Find the symbols on these drawings and add the ones that are things to count (devices, fixtures, equipment) as count items named for what they are. Use the legend if there is one. Then tell me what you added, and what you left out and why.",
    ),
    (
        "Measure conduit",
        "Find the conduit runs on the sheet on screen and measure them, snapped to the linework",
        "Measure the conduit runs on the sheet that is on screen in StubUp: find how conduit is drawn, then add the runs as length items by size or type, on the linework. Tell me what you could not tell apart.",
    ),
    (
        "Set the scales",
        "Read each sheet's scale from what is written or drawn on it",
        "Set the scale of every sheet from what is written or drawn on it. Calibrate from a scale bar or a dimension where there is one. List any sheet you could not be sure of instead of guessing.",
    ),
    (
        "Mark outside the cut lines",
        "Find match lines, borders and title blocks, and leave what is outside them out of the count",
        "On every sheet, find the cut lines of the drawing (match lines, the border, the title block, and legends, schedules and notes beside the plan) and mark what lies outside the part to take off as not counted. Show me what you marked.",
    ),
];

pub fn panel(app: &mut App, ui: &mut egui::Ui) {
    if !app.ai.open || !app.platform.claude {
        return;
    }
    egui::Panel::right("assistant")
        .default_size(300.0)
        .show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.strong("Claude");
                let (dot, text) = if app.ai.connected() {
                    (Color32::from_rgb(46, 160, 67), "connected")
                } else {
                    (Color32::GRAY, "not connected")
                };
                let (spot, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter().circle_filled(spot.center(), 4.0, dot);
                ui.label(RichText::new(text).weak());
            });
            ui.separator();
            ui.label(
                "Claude Code runs in a terminal window of its own and works on this takeoff: it can look at the sheets, count symbols, measure runs, set scales and mark regions. What it does shows here and can be undone.",
            );
            ui.add_space(4.0);
            if ui
                .action_button("Open Claude")
                .on_hover_text("Open a terminal window running Claude Code, connected to this takeoff. It signs in for itself, with your Claude subscription or an API key.")
                .clicked()
            {
                launch(app, None);
            }
            ui.add_space(2.0);
            ui.label(RichText::new("Or start it on a job:").weak());
            ui.horizontal_wrapped(|ui| {
                for (label, hint, request) in REQUESTS {
                    if ui
                        .add_enabled(!app.job.sheets.is_empty(), crate::theme::ActionButton::new(label))
                        .on_hover_text(hint)
                        .clicked()
                    {
                        launch(app, Some(request));
                    }
                }
            });
            ui.add_space(6.0);
            ui.label(RichText::new("Or use it from any Claude Code session:").weak());
            if ui
                .action_button("Connect Claude Code")
                .on_hover_text("Add this takeoff's tools to Claude Code for good (it runs: claude mcp add --scope user stubup). Any session you start then has them while StubUp is open. Do it again if you move StubUp to another folder.")
                .clicked()
            {
                connect(app);
            }
            if let Some(note) = &app.ai.note {
                ui.label(RichText::new(note).weak().small());
            }
            ui.label(
                RichText::new("Skills for takeoffs and estimates: in Claude Code, type\n/plugin marketplace add thescruggs/estimatePdf\n/plugin install stubup@stubup")
                    .weak()
                    .small(),
            );
            if let Some(problem) = &app.ai.problem {
                ui.add_space(4.0);
                ui.colored_label(Color32::from_rgb(220, 80, 60), problem);
            }
            if let Some(command) = app.ai.command.clone() {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui
                        .action_small_button("Copy command")
                        .on_hover_text(format!("To start Claude Code in a terminal of your own while this window is open:\n{command}"))
                        .clicked()
                    {
                        ui.ctx().copy_text(command);
                        app.status = "Copied. Paste it into a terminal.".to_string();
                    }
                });
            }
            ui.add_space(4.0);
            ui.label(
                RichText::new("Pictures and text of the sheets Claude looks at are sent to Anthropic. Check its quantities as you would your own.")
                    .weak()
                    .small(),
            );
            ui.separator();
            ui.horizontal(|ui| {
                ui.strong("What it did");
                if !app.ai.log.is_empty() && ui.action_small_button("Clear").clicked() {
                    app.ai.log.retain(|e| e.done.is_none());
                }
            });
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    if app.ai.log.is_empty() {
                        ui.label(RichText::new("Nothing yet.").weak());
                    }
                    for entry in &app.ai.log {
                        ui.horizontal_wrapped(|ui| {
                            match &entry.done {
                                None => {
                                    ui.spinner();
                                }
                                Some(Ok(_)) => {
                                    ui.label(RichText::new("✔").color(Color32::from_rgb(46, 160, 67)));
                                }
                                Some(Err(_)) => {
                                    ui.label(RichText::new("✖").color(Color32::from_rgb(220, 80, 60)));
                                }
                            }
                            ui.label(&entry.what);
                        });
                        match &entry.done {
                            Some(Ok(text)) => {
                                ui.label(RichText::new(text).weak().small());
                            }
                            Some(Err(text)) => {
                                ui.label(RichText::new(text).color(Color32::from_rgb(220, 80, 60)));
                            }
                            None => {}
                        }
                        ui.add_space(4.0);
                    }
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_words_survive_quotes() {
        assert_eq!(sh_quote("it's"), "'it'\\''s'");
        assert_eq!(sh_quote("/a b/c"), "'/a b/c'");
    }

    /// The script hands Claude Code the configuration and the request whole, whatever
    /// characters are in them.
    #[cfg(unix)]
    #[test]
    fn the_script_passes_paths_and_the_request_whole() {
        let dir = std::env::temp_dir().join(format!("stubup-script-{}", std::process::id()));
        let work = dir.join("Bob's job");
        std::fs::create_dir_all(&work).expect("temp dir");
        // In place of Claude Code: a script that writes each argument on a line of its own.
        let fake = dir.join("fake claude");
        std::fs::write(
            &fake,
            "#!/bin/sh\nfor a in \"$@\"; do echo \"$a\"; done; pwd\n",
        )
        .expect("writes");
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).expect("chmod");
        }
        let config = dir.join("mcp config.json");
        let request = "Count the \"GFI\" ones; don't guess $HOME";
        let text = script_text(&fake.display().to_string(), &config, &work, Some(request));
        let path = dir.join("claude.sh");
        std::fs::write(&path, text).expect("writes");
        let out = std::process::Command::new("sh")
            .arg(&path)
            .output()
            .expect("runs");
        let lines: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::to_string)
            .collect();
        assert_eq!(
            lines[..5],
            [
                "--mcp-config".to_string(),
                config.display().to_string(),
                "--allowedTools".to_string(),
                "mcp__stubup".to_string(),
                "--".to_string(),
            ],
            "{lines:?}"
        );
        assert_eq!(lines[5], request);
        assert!(lines[6].ends_with("Bob's job"), "{lines:?}");
        // Without Claude Code it says so and stops, instead of closing at once.
        let text = script_text("no-such-claude-program", &config, &work, None);
        std::fs::write(&path, text).expect("writes");
        let out = std::process::Command::new("sh")
            .arg(&path)
            .stdin(std::process::Stdio::null())
            .output()
            .expect("runs");
        assert!(String::from_utf8_lossy(&out.stdout).contains("not installed"));
        assert_eq!(out.status.code(), Some(1));
    }

    #[test]
    fn a_proof_needs_the_token_and_the_nonce() {
        let (token, nonce) = (token(), nonce());
        assert_eq!(nonce.len(), 32);
        assert_eq!(proof(&token, &nonce), proof(&token, &nonce));
        assert_eq!(proof(&token, &nonce).len(), 32);
        assert_ne!(proof(&token, &nonce), proof(&token, &self::nonce()));
        assert_ne!(proof(&token, &nonce), proof(&self::token(), &nonce));
    }

    #[test]
    fn lines_are_read_only_up_to_their_limit() {
        let mut short = &b"hello\r\nworld"[..];
        assert_eq!(read_line(&mut short, 8).unwrap(), Some(b"hello".to_vec()));
        assert_eq!(read_line(&mut short, 8).unwrap(), Some(b"world".to_vec()));
        assert_eq!(read_line(&mut short, 8).unwrap(), None);
        let mut long = &[b'x'; 100][..];
        assert_eq!(read_line(&mut long, 8).unwrap(), None);
    }

    /// The files Claude Code is started with are for this user only.
    #[cfg(unix)]
    #[test]
    fn private_files_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("stubup-private-{}", std::process::id()));
        std::fs::write(&path, "left over").expect("writes");
        write_private(&path, "secret", false).expect("writes");
        let meta = std::fs::metadata(&path).expect("there");
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::read_to_string(&path).expect("reads"), "secret");
        write_private(&path, "#!/bin/sh\n", true).expect("writes");
        let meta = std::fs::metadata(&path).expect("there");
        assert_eq!(meta.permissions().mode() & 0o777, 0o700);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn tokens_differ() {
        assert_ne!(token(), token());
        assert_eq!(token().len(), 64);
    }
}
