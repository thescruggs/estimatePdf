//! The assistant's tools, called the way Claude Code's bridge calls them: over the local
//! socket, one JSON-RPC message per line, with the app polled as its window would poll it.

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::PathBuf,
    sync::mpsc::{Receiver, channel},
    time::Duration,
};

use egui_kittest::{Harness, kittest::Queryable};
use estimate_app::App;
use serde_json::{Value, json};

/// A one-page PDF of the given size.
fn pdf(w: f64, h: f64, resources: &str, content: &str) -> Vec<u8> {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Resources << {resources} >> /Contents 4 0 R >>"
        ),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objs.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// A 400×300 sheet (PDF y up): three copies of a symbol, an L-shaped run, a 72-point scale
/// bar, a dashed match line down the sheet at x = 330 with a fourth symbol beyond it, a line
/// drawn as separate dashes, and a scale note.
fn drawing() -> Vec<u8> {
    let symbol = "0 0 10 10 re S 0 0 m 10 10 l S 5 0 m 5 -8 l S";
    let at = |x: f64, y: f64| format!("q 1 0 0 1 {x} {y} cm {symbol} Q\n");
    let font = "/Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >>";
    // A line a CAD program exploded into ten separate dashes, along the top.
    let dashes: String = (0..10)
        .map(|i| format!("{} 285 m {} 285 l S\n", 20 + i * 14, 30 + i * 14))
        .collect();
    let content = format!(
        "{}{}{}{}0.5 w 40 60 m 240 60 l 240 150 l S\n\
         100 30 m 172 30 l S\n\
         q 2 w [8 4] 0 d 330 10 m 330 290 l S Q\n\
         {dashes}\
         BT /F1 8 Tf 1 0 0 1 40 15 Tm (SCALE: 1/8\" = 1'-0\") Tj ET\n\
         BT /F1 8 Tf 1 0 0 1 335 150 Tm (MATCH LINE) Tj ET\n",
        at(50.0, 200.0),
        at(150.0, 200.0),
        at(250.0, 220.0),
        at(360.0, 200.0),
    );
    pdf(400.0, 300.0, font, &content)
}

/// Say hello to the tool server as a bridge does, and return its answer: the proof that it
/// knows the token.
fn greet(out: &mut TcpStream, nonce: &str) -> String {
    writeln!(out, "hello {nonce}").expect("says hello");
    out.set_read_timeout(Some(Duration::from_secs(10)))
        .expect("timeout");
    // Byte by byte, so nothing after the line is taken from the stream.
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    while out.read(&mut byte).expect("the proof") == 1 && byte[0] != b'\n' {
        line.push(byte[0]);
    }
    out.set_read_timeout(None).expect("timeout");
    String::from_utf8(line).expect("text")
}

/// Connect to the tool server as a bridge does: check that it is the window, then give the
/// token.
fn connect(port: u16, token: &str) -> TcpStream {
    let mut out = TcpStream::connect(("127.0.0.1", port)).expect("connects");
    let nonce = "0123456789abcdef0123456789abcdef";
    let proof = greet(&mut out, nonce);
    assert_eq!(
        proof,
        estimate_app::ai::proof(token, nonce),
        "not the window"
    );
    writeln!(out, "{token}").expect("sends the token");
    out
}

/// The app with the drawing open and a connection to its tool server.
struct Bench {
    app: App,
    out: TcpStream,
    answers: Receiver<Value>,
    next: u64,
    _dir: PathBuf,
}

impl Bench {
    fn new(name: &str) -> Bench {
        let dir =
            std::env::temp_dir().join(format!("stubup-ai-test-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let file = dir.join("E-101.pdf");
        std::fs::write(&file, drawing()).expect("writes the drawing");
        let mut app = App::new();
        app.add_files(&[file]);
        let (port, token) = app.ai.serve(None).expect("serves");
        let out = connect(port, &token);
        let read = out.try_clone().expect("clones");
        let (tx, answers) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(read).lines().map_while(Result::ok) {
                if let Ok(v) = serde_json::from_str(&line) {
                    let _ = tx.send(v);
                }
            }
        });
        Bench {
            app,
            out,
            answers,
            next: 0,
            _dir: dir,
        }
    }

    /// Send a request and poll the app until it is answered.
    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let message =
            json!({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params});
        writeln!(self.out, "{message}").expect("sends");
        for _ in 0..2000 {
            self.app.poll();
            if let Ok(answer) = self.answers.recv_timeout(Duration::from_millis(5)) {
                assert_eq!(answer["id"], json!(self.next));
                return answer;
            }
        }
        panic!("no answer to {method} {params}");
    }

    /// Call a tool; returns its text and whether it failed.
    fn tool(&mut self, name: &str, args: Value) -> (String, bool) {
        let answer = self.request("tools/call", json!({"name": name, "arguments": args}));
        let result = &answer["result"];
        let text = result["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        (text, result["isError"] == json!(true))
    }

    /// Call a tool that must succeed.
    fn ok(&mut self, name: &str, args: Value) -> String {
        let (text, failed) = self.tool(name, args.clone());
        assert!(!failed, "{name} {args} failed: {text}");
        text
    }

    fn sheet(&self) -> u64 {
        self.app.job.sheets[0].id
    }
}

#[test]
fn the_server_introduces_itself_and_lists_its_tools() {
    let mut b = Bench::new("hello");
    let hello = b.request("initialize", json!({"protocolVersion": "2025-06-18"}));
    assert_eq!(hello["result"]["protocolVersion"], "2025-06-18");
    assert!(
        hello["result"]["instructions"]
            .as_str()
            .is_some_and(|s| s.contains("points"))
    );
    let tools = b.request("tools/list", json!({}));
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .expect("a list")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    for wanted in [
        "find_symbols",
        "trace_run",
        "measure_run",
        "set_scale",
        "calibrate",
        "add_region",
        "view_sheet",
    ] {
        assert!(names.contains(&wanted), "{wanted} is not offered");
    }
    let unknown = b.request("nonsense", json!({}));
    assert_eq!(unknown["error"]["code"], -32601);
    let (text, failed) = b.tool("no_such_tool", json!({}));
    assert!(failed, "{text}");
    b.app.poll();
    assert!(b.app.ai.connected());
}

#[test]
fn a_wrong_token_is_not_served() {
    let mut b = Bench::new("token");
    let (port, _) = b.app.ai.serve(None).expect("serving");
    let mut stranger = TcpStream::connect(("127.0.0.1", port)).expect("connects");
    greet(&mut stranger, "fedcba9876543210fedcba9876543210");
    // The server may hang up as soon as it has read the wrong token: a write after that
    // failing is the same answer as nothing coming back.
    let _ = writeln!(stranger, "not-the-token");
    let _ = writeln!(
        stranger,
        "{}",
        json!({"jsonrpc": "2.0", "id": 1, "method": "ping"})
    );
    let mut line = String::new();
    let read = BufReader::new(stranger).read_line(&mut line).unwrap_or(0);
    assert_eq!(read, 0, "answered a stranger: {line}");

    // Nor one that starts with the token, without asking the window to prove itself first.
    let (_, token) = b.app.ai.serve(None).expect("serving");
    let mut hasty = TcpStream::connect(("127.0.0.1", port)).expect("connects");
    let _ = writeln!(hasty, "{token}");
    let _ = writeln!(
        hasty,
        "{}",
        json!({"jsonrpc": "2.0", "id": 1, "method": "ping"})
    );
    let mut line = String::new();
    let read = BufReader::new(hasty).read_line(&mut line).unwrap_or(0);
    assert_eq!(read, 0, "answered without the greeting: {line}");
}

/// A connection that sends a flood with no line break is hung up on, not read to the end.
#[test]
fn a_flood_before_the_token_is_cut_off() {
    let mut b = Bench::new("flood");
    let (port, _) = b.app.ai.serve(None).expect("serving");
    let mut flood = TcpStream::connect(("127.0.0.1", port)).expect("connects");
    flood
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("timeout");
    let chunk = vec![b'x'; 64 * 1024];
    for _ in 0..16 {
        // Once the server has hung up, writing fails: that is the answer wanted.
        if flood.write_all(&chunk).is_err() {
            break;
        }
    }
    let mut answer = Vec::new();
    match flood.read_to_end(&mut answer) {
        Ok(_) => assert!(answer.is_empty(), "answered a flood"),
        Err(e) => assert!(
            !matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ),
            "the connection was left open: {e}"
        ),
    }
    b.app.poll();
    assert!(b.app.ai.log.is_empty());
}

#[test]
fn symbols_are_found_named_and_counted() {
    let mut b = Bench::new("symbols");
    let sheet = b.sheet();
    let takeoff: Value = serde_json::from_str(&b.ok("get_takeoff", json!({}))).expect("json");
    assert_eq!(takeoff["sheets"][0]["id"], json!(sheet));

    let answer = b.request(
        "tools/call",
        json!({"name": "find_symbols", "arguments": {}}),
    );
    let content = answer["result"]["content"].as_array().expect("content");
    assert_eq!(content[0]["type"], "image", "{answer}");
    let listing = content[1]["text"].as_str().expect("text");
    let id: u64 = listing
        .lines()
        .find(|l| l.contains(" 4 on 1 sheet"))
        .and_then(|l| l.split(':').next()?.parse().ok())
        .unwrap_or_else(|| panic!("the symbol drawn four times is not listed:\n{listing}"));

    let added = b.ok(
        "add_symbols",
        json!({"symbols": [{"id": id, "name": "Duplex receptacle"}]}),
    );
    assert!(added.contains("Duplex receptacle"), "{added}");
    let item = b
        .app
        .job
        .items
        .iter()
        .find(|i| i.name == "Duplex receptacle")
        .expect("the item");
    assert_eq!(b.app.job.summary().count_total(item.id), 4);

    // The same symbol counted from one copy of it. In display space y is down: the copy at
    // PDF (50, 200) with its tail is the box x 50–60, y 90–108.
    let counted: Value = serde_json::from_str(&b.ok(
        "count_symbol",
        json!({"sheet": sheet, "rect": [48, 88, 62, 110], "name": "Picked"}),
    ))
    .expect("json");
    assert_eq!(counted["total"], 4, "{counted}");

    // One undo takes the picked item away again; the named one stays.
    b.app.undo();
    assert!(b.app.job.items.iter().all(|i| i.name != "Picked"));
    assert!(
        b.app
            .job
            .items
            .iter()
            .any(|i| i.name == "Duplex receptacle")
    );
}

#[test]
fn runs_are_traced_and_snapped() {
    let mut b = Bench::new("runs");
    let sheet = b.sheet();
    // The L-shaped run is 200 + 90 points; a point near it is enough.
    let traced: Value = serde_json::from_str(&b.ok(
        "trace_run",
        json!({"sheet": sheet, "at": [120, 241], "item": "3/4 in EMT"}),
    ))
    .expect("json");
    assert!(
        traced["length"]
            .as_str()
            .is_some_and(|l| l.contains("290.0 pt")),
        "{traced}"
    );
    let (again, failed) = b.tool(
        "trace_run",
        json!({"sheet": sheet, "at": [120, 240], "item": "3/4 in EMT"}),
    );
    assert!(failed && again.contains("already"), "{again}");

    // Points a few points off the run's corners land on them.
    let measured: Value = serde_json::from_str(&b.ok(
        "measure_run",
        json!({"sheet": sheet, "points": [[42, 238], [238, 242], [241, 152]], "item": "1 in EMT"}),
    ))
    .expect("json");
    assert_eq!(
        measured["points"][0]["point"],
        json!([40.0, 240.0]),
        "{measured}"
    );
    assert_eq!(measured["points"][1]["point"], json!([240.0, 240.0]));
    assert_eq!(measured["points"][2]["point"], json!([240.0, 150.0]));
    assert!(
        measured["length"]
            .as_str()
            .is_some_and(|l| l.contains("290.0 pt"))
    );

    let (text, failed) = b.tool(
        "trace_run",
        json!({"sheet": sheet, "at": [20, 20], "item": "x"}),
    );
    assert!(failed && text.contains("no line"), "{text}");
    let run = measured["run"].as_u64().expect("run id");
    let item = measured["item"].as_u64().expect("item id");
    b.ok(
        "name_measurement",
        json!({"item": item, "measurement": run, "name": "Feeder to LP-1"}),
    );
    assert!(b.ok("quantities", json!({})).contains("Feeder to LP-1"));
    b.ok(
        "remove_measurement",
        json!({"item": item, "measurement": run}),
    );
    assert!(
        b.app
            .job
            .item(item)
            .and_then(|i| i.length())
            .is_some_and(|l| l.runs.is_empty())
    );
}

#[test]
fn the_scale_is_read_set_and_calibrated() {
    let mut b = Bench::new("scale");
    let sheet = b.sheet();
    let info: Value =
        serde_json::from_str(&b.ok("sheet_info", json!({"sheet": sheet}))).expect("json");
    assert_eq!(info["width"], 400.0);
    assert_eq!(info["scales_written_on_it"][0], "1/8\" = 1'-0\"", "{info}");
    let set = b.ok("set_scale", json!({"scale": "1/8\" = 1'-0\""}));
    assert!(set.contains("8.00 ft"), "{set}");
    let (bad, failed) = b.tool("set_scale", json!({"scale": "about right"}));
    assert!(failed, "{bad}");

    // The scale bar is 72 points long; ends given a little off are snapped to it.
    let lines = b.ok(
        "find_lines",
        json!({"sheet": sheet, "min_length": 60, "rect": [90, 260, 180, 280]}),
    );
    assert!(
        lines.contains("[100.0,270.0] to [172.0,270.0] horizontal, 72 long"),
        "{lines}"
    );
    let done = b.ok(
        "calibrate",
        json!({"sheet": sheet, "a": [101, 271], "b": [171, 269], "length": "16ft"}),
    );
    assert!(done.contains("16.00 ft"), "{done}");
}

#[test]
fn what_is_beyond_the_match_line_is_left_out() {
    let mut b = Bench::new("cut");
    let sheet = b.sheet();
    b.ok(
        "count_symbol",
        json!({"sheet": sheet, "rect": [48, 88, 62, 110], "name": "Receptacle"}),
    );
    // The dashed match line is found as one line, and named by the text beside it.
    let lines = b.ok("find_lines", json!({"sheet": sheet, "min_length": 200}));
    let cut = lines
        .lines()
        .find(|l| l.contains("vertical") && l.contains("dash 8,4"))
        .unwrap_or_else(|| panic!("the match line is not listed:\n{lines}"));
    assert!(cut.starts_with("[330.0,10.0] to [330.0,290.0]"), "{cut}");
    // Dashes drawn one by one along a line are one line.
    let dashed = b.ok(
        "find_lines",
        json!({"sheet": sheet, "min_length": 100, "rect": [0, 0, 400, 30]}),
    );
    assert!(
        dashed.contains("[20.0,15.0] to [156.0,15.0] horizontal, 136 long")
            && dashed.contains("in 10 pieces"),
        "{dashed}"
    );
    let text = b.ok("sheet_text", json!({"sheet": sheet, "contains": "match"}));
    assert!(text.contains("MATCH LINE"), "{text}");

    let region = b.ok(
        "add_region",
        json!({"sheet": sheet, "rect": [330, 0, 400, 300], "kind": "exclude"}),
    );
    assert!(region.contains("from 4 to 3"), "{region}");
    let takeoff: Value = serde_json::from_str(&b.ok("get_takeoff", json!({}))).expect("json");
    assert_eq!(takeoff["regions"][0]["kind"], "exclude");
    assert_eq!(takeoff["items"][0]["total"], 3);

    // The picture shows it: a PNG, with where it is on the sheet.
    let answer = b.request(
        "tools/call",
        json!({"name": "view_sheet", "arguments": {"sheet": sheet, "rect": [300, 50, 400, 150]}}),
    );
    let content = answer["result"]["content"].as_array().expect("content");
    assert_eq!(content[0]["mimeType"], "image/png", "{answer}");
    assert!(
        content[0]["data"]
            .as_str()
            .is_some_and(|d| d.starts_with("iVBOR"))
    );
    assert!(
        content[1]["text"]
            .as_str()
            .is_some_and(|t| t.contains("[300.0,50.0,400.0,150.0]")),
        "{answer}"
    );

    let id = takeoff["regions"][0]["id"].as_u64().expect("id");
    b.ok("remove_region", json!({"region": id}));
    assert_eq!(
        b.app
            .job
            .summary()
            .counts
            .iter()
            .map(|r| r.total)
            .sum::<usize>(),
        4
    );
}

#[test]
fn the_drawing_is_read_as_geometry() {
    let mut b = Bench::new("read");
    let sheet = b.sheet();
    // The first symbol, point by point: a closed box, its diagonal and its tail, in one style.
    let vectors = b.ok(
        "read_vectors",
        json!({"sheet": sheet, "rect": [48, 88, 62, 110]}),
    );
    assert!(
        vectors.contains("3 paths in 1 line style touch"),
        "{vectors}"
    );
    assert!(
        vectors.contains("[50.0,100.0] [60.0,100.0] [60.0,90.0] [50.0,90.0] [50.0,100.0] closed"),
        "{vectors}"
    );
    assert!(vectors.contains("[55.0,100.0] [55.0,108.0]"), "{vectors}");
    let style: u64 = vectors
        .lines()
        .find_map(|l| l.strip_prefix("style ")?.split(':').next()?.parse().ok())
        .expect("a style number");
    let none = b.ok(
        "read_vectors",
        json!({"sheet": sheet, "rect": [48, 88, 62, 110], "style": style + 50}),
    );
    assert!(none.contains("No linework"), "{none}");
    // The whole sheet is too much to write out, and is summarised instead... unless it is small.
    let all = b.ok(
        "read_vectors",
        json!({"sheet": sheet, "rect": [0, 0, 400, 300]}),
    );
    assert!(all.contains("dash 8,4"), "{all}");

    // The four symbols are four shapes that are alike.
    let shapes = b.ok("read_shapes", json!({"sheet": sheet}));
    assert_eq!(
        shapes.lines().filter(|l| l.ends_with("4 alike")).count(),
        4,
        "{shapes}"
    );
    let one = b.ok(
        "read_shapes",
        json!({"sheet": sheet, "rect": [40, 80, 70, 115]}),
    );
    assert!(one.starts_with("1 shape in that box"), "{one}");

    // What a box would match, without adding anything.
    let tried: Value = serde_json::from_str(&b.ok(
        "try_symbol",
        json!({"sheet": sheet, "rect": [48, 88, 62, 110]}),
    ))
    .expect("json");
    assert_eq!(tried["copies_on_this_sheet"], 4, "{tried}");
    assert_eq!(tried["symbol"]["lines"], 6, "{tried}");
    assert!(b.app.job.items.is_empty());
    let (text, failed) = b.tool(
        "try_symbol",
        json!({"sheet": sheet, "rect": [300, 200, 310, 210]}),
    );
    assert!(failed, "{text}");

    let blocks: Value =
        serde_json::from_str(&b.ok("read_blocks", json!({"sheet": sheet}))).expect("json");
    assert_eq!(blocks["made_of"], "vector", "{blocks}");
    assert!(blocks["blocks"].as_array().is_some_and(Vec::is_empty));
    let grid = b.ok("read_grid", json!({"sheet": sheet}));
    assert!(grid.contains("No column grid"), "{grid}");

    // A point on the run: the line it is on, and once traced, the run itself.
    b.ok(
        "trace_run",
        json!({"sheet": sheet, "at": [120, 240], "item": "EMT"}),
    );
    let at: Value =
        serde_json::from_str(&b.ok("what_is_at", json!({"sheet": sheet, "at": [120, 241]})))
            .expect("json");
    assert_eq!(at["nearest_lines"][0]["away"], 1.0, "{at}");
    assert_eq!(at["takeoff"]["run"]["name"], "EMT", "{at}");
    assert_eq!(at["takeoff"]["found_symbols_count_here"], true);
}

/// A sheet with tags: each is listed with where it is written.
#[test]
fn tags_are_read_with_their_places() {
    let dir = std::env::temp_dir().join(format!("stubup-ai-test-{}-tags", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let font = "/Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >>";
    let content = "BT /F1 8 Tf 1 0 0 1 60 200 Tm (LP-1) Tj ET\n\
                   BT /F1 8 Tf 1 0 0 1 200 200 Tm (LP-1) Tj ET\n\
                   BT /F1 8 Tf 1 0 0 1 300 100 Tm (EF-3) Tj ET\n\
                   10 10 m 390 10 l S";
    let file = dir.join("E-301.pdf");
    std::fs::write(&file, pdf(400.0, 300.0, font, content)).expect("writes");
    let mut b = Bench::new("tags");
    b.ok("add_drawings", json!({"files": [file]}));
    let sheet = b.app.job.sheets[1].id;
    let tags = b.ok("read_tags", json!({"sheet": sheet}));
    assert!(tags.starts_with("2 tags written 3 times"), "{tags}");
    let lp = tags
        .lines()
        .find(|l| l.starts_with("LP-1 ×2"))
        .unwrap_or_else(|| panic!("{tags}"));
    assert_eq!(lp.matches('[').count(), 2, "{lp}");
    let part = b.ok(
        "read_tags",
        json!({"sheet": sheet, "rect": [250, 150, 400, 250]}),
    );
    assert!(
        part.starts_with("1 tag written 1 time") && part.contains("EF-3"),
        "{part}"
    );
}

#[test]
fn counts_are_made_named_and_corrected_by_hand() {
    let mut b = Bench::new("hand");
    let sheet = b.sheet();
    // A count with no symbol, marked by hand.
    let made: Value =
        serde_json::from_str(&b.ok("new_item", json!({"kind": "count", "name": "Junction box"})))
            .expect("json");
    let item = made["item"].as_u64().expect("id");
    let added = b.ok(
        "add_marks",
        json!({"item": item, "sheet": sheet, "points": [[100, 100], [200, 120], [100, 101]]}),
    );
    assert!(
        added.contains("2 marks added") && added.contains("1 already counted"),
        "{added}"
    );
    let marks = b.ok("list_marks", json!({"item": item}));
    assert!(marks.starts_with("2 marks, 2 counted"), "{marks}");
    let removed = b.ok(
        "remove_marks",
        json!({"item": item, "sheet": sheet, "points": [[200, 120]]}),
    );
    assert!(removed.contains("from 2 to 1"), "{removed}");

    // A found symbol taken out by hand stays out when counted again, and is put back by hand.
    let counted: Value = serde_json::from_str(&b.ok(
        "count_symbol",
        json!({"sheet": sheet, "rect": [48, 88, 62, 110], "name": "Symbol"}),
    ))
    .expect("json");
    let symbol = counted["item"].as_u64().expect("id");
    b.ok(
        "remove_marks",
        json!({"item": symbol, "sheet": sheet, "points": [[55, 95]]}),
    );
    let again: Value =
        serde_json::from_str(&b.ok("count_again", json!({"item": symbol}))).expect("json");
    assert_eq!(again["total"], 3, "{again}");
    let back = b.ok(
        "add_marks",
        json!({"item": symbol, "sheet": sheet, "points": [[55, 95]]}),
    );
    assert!(
        back.contains("1 removed one put back") && back.contains("from 3 to 4"),
        "{back}"
    );

    // Matching settings: upright copies only still finds all four here; nonsense is refused.
    let strict: Value = serde_json::from_str(&b.ok(
        "set_symbol_options",
        json!({"item": symbol, "rotation": "none", "tolerance": 0.3}),
    ))
    .expect("json");
    assert_eq!(strict["total"], 4, "{strict}");
    let (text, failed) = b.tool("set_symbol_options", json!({"item": item, "tolerance": 1}));
    assert!(failed && text.contains("nothing to match"), "{text}");

    // Named, coloured and hidden.
    let shown: Value = serde_json::from_str(&b.ok(
        "update_item",
        json!({"item": symbol, "name": "GFCI receptacle", "group": "Power", "color": "#112233", "hidden": true}),
    ))
    .expect("json");
    assert_eq!(shown["name"], "GFCI receptacle");
    let it = b.app.job.item(symbol).expect("item");
    assert!(it.hidden && it.color == [0x11, 0x22, 0x33]);
    assert_eq!(it.group, "Power");
    assert_eq!(shown["group"], "Power");
    let (text, failed) = b.tool(
        "add_marks",
        json!({"item": 9999, "sheet": sheet, "points": [[1, 1]]}),
    );
    assert!(failed && text.contains("no item"), "{text}");
}

#[test]
fn quantities_are_ordered_exported_and_saved() {
    let mut b = Bench::new("files");
    let sheet = b.sheet();
    let dir = b._dir.clone();
    b.ok("set_scale", json!({"scale": "1/8in=1ft"}));
    b.ok(
        "count_symbol",
        json!({"sheet": sheet, "rect": [48, 88, 62, 110], "name": "Receptacle"}),
    );
    let traced: Value = serde_json::from_str(&b.ok(
        "trace_run",
        json!({"sheet": sheet, "at": [120, 240], "item": "3/4 in EMT"}),
    ))
    .expect("json");
    let emt = traced["item"].as_u64().expect("id");
    let count = b
        .app
        .job
        .items
        .iter()
        .find(|i| i.is_count())
        .expect("count")
        .id;

    // 32.22 ft measured; three conductors, an 8 ft drop per receptacle (4), 10% waste.
    let order: Value = serde_json::from_str(&b.ok(
        "set_length_extras",
        json!({"item": emt, "multiplier": 3, "waste_percent": 10, "drop": "8ft", "one_drop_per_counted": count}),
    ))
    .expect("json");
    assert_eq!(order["measured"], 32.2, "{order}");
    assert_eq!(order["length_to_order"], 211.9, "{order}");

    // An area with a cut-out, and a volume.
    let slab: Value = serde_json::from_str(&b.ok(
        "add_area",
        json!({"sheet": sheet, "item": "Slab", "rect": [40, 150, 240, 240], "snap": false}),
    ))
    .expect("json");
    assert_eq!(slab["quantity"], "222.22 sq ft", "{slab}");
    let cut: Value = serde_json::from_str(&b.ok(
        "add_cutout",
        json!({"item": slab["item"], "shape": slab["shape"], "circle": {"center": [140, 195], "radius": 9}}),
    ))
    .expect("json");
    assert_eq!(cut["cut_outs"], 1, "{cut}");
    let pad: Value = serde_json::from_str(&b.ok(
        "add_area",
        json!({"sheet": sheet, "item": "Pad", "polygon": [[10, 10], [100, 10], [100, 55]], "depth": "6in", "snap": false}),
    ))
    .expect("json");
    assert!(
        pad["quantity"]
            .as_str()
            .is_some_and(|q| q.ends_with("cu ft")),
        "{pad}"
    );
    let (text, failed) = b.tool("add_area", json!({"sheet": sheet, "item": "x", "rect": [0, 0, 9, 9], "circle": {"center": [1, 1], "radius": 2}}));
    assert!(failed && text.contains("exactly one"), "{text}");

    b.ok("set_sheet_zone", json!({"sheet": sheet, "zone": "Level 1"}));
    b.ok("rename_sheet", json!({"sheet": sheet, "name": "E-201"}));
    let csv = b.ok("quantities", json!({}));
    for wanted in [
        "Receptacle",
        "3/4 in EMT",
        "211.9",
        "Slab",
        "Pad",
        "Level 1",
        "E-201",
    ] {
        assert!(
            csv.contains(wanted),
            "{wanted} is not in the quantities:\n{csv}"
        );
    }

    // Written out: the CSV, the marked-up drawing and the takeoff itself.
    let (text, failed) = b.tool("export_csv", json!({"path": "relative.csv"}));
    assert!(failed && text.contains("absolute"), "{text}");
    let csv_path = dir.join("quantities.csv");
    b.ok("export_csv", json!({"path": csv_path}));
    assert_eq!(std::fs::read_to_string(&csv_path).expect("the CSV"), csv);
    // The flat list for Accubid, with the code given to an item in its Part column.
    b.ok("update_item", json!({"item": count, "code": "REC-20"}));
    let accubid_path = dir.join("accubid.csv");
    let written = b.ok("export_accubid", json!({"path": accubid_path}));
    assert!(written.contains("3 items have no code"), "{written}");
    let accubid = std::fs::read_to_string(&accubid_path).expect("the list");
    assert!(
        accubid.starts_with("Item,Qty,Unit,Part,Location,Group,Note\n"),
        "{accubid}"
    );
    assert!(
        accubid.contains("\nReceptacle,4,ea,REC-20,Level 1,,\n"),
        "{accubid}"
    );
    assert!(
        accubid.contains("\n3/4 in EMT,211.93,ft,,Level 1,,"),
        "{accubid}"
    );
    let marked = b.ok("export_marked_pdf", json!({"folder": dir.join("marked")}));
    assert!(marked.contains("Wrote 1 marked-up PDF:"), "{marked}");
    assert!(
        std::fs::read(dir.join("marked").join("E-101-takeoff.pdf"))
            .is_ok_and(|b| b.starts_with(b"%PDF"))
    );
    let (text, failed) = b.tool("save_takeoff", json!({}));
    assert!(failed && text.contains("path"), "{text}");
    let saved = dir.join("takeoff.json");
    b.ok("save_takeoff", json!({"path": saved}));
    assert!(!b.app.dirty);

    // Undo and redo, an edit that makes the takeoff unsaved, and opening over it.
    b.ok("set_unit", json!({"unit": "m"}));
    assert!(b.ok("quantities", json!({})).contains(",m,"));
    b.ok("undo", json!({}));
    assert!(b.ok("quantities", json!({})).contains(",ft,"));
    b.ok("redo", json!({}));
    // Unsaved changes are never thrown away by a tool: they are saved first.
    let (text, failed) = b.tool(
        "open_takeoff",
        json!({"path": saved, "discard_changes": true}),
    );
    assert!(failed && text.contains("unsaved"), "{text}");
    b.ok("save_takeoff", json!({}));
    let opened = b.ok("open_takeoff", json!({"path": saved}));
    assert!(opened.contains(": 1 sheet, "), "{opened}");
    assert!(b.ok("quantities", json!({})).contains(",m,"));
}

#[test]
fn files_are_written_only_where_they_should_be() {
    let mut b = Bench::new("guarded");
    let dir = b._dir.clone();
    // The wrong kind of file is refused, whatever case the extension is in.
    let (text, failed) = b.tool("export_csv", json!({"path": dir.join("notes.txt")}));
    assert!(failed && text.contains(".csv"), "{text}");
    let (text, failed) = b.tool("save_takeoff", json!({"path": dir.join("takeoff.csv")}));
    assert!(failed && text.contains(".json"), "{text}");
    b.ok("export_csv", json!({"path": dir.join("UPPER.CSV")}));

    // A file that was there already is not replaced...
    let theirs = dir.join("theirs.csv");
    std::fs::write(&theirs, "the user's own").expect("writes");
    for tool in ["export_csv", "export_accubid"] {
        let (text, failed) = b.tool(tool, json!({"path": theirs}));
        assert!(failed && text.contains("new file name"), "{tool}: {text}");
    }
    let (text, failed) = b.tool("save_takeoff", json!({"path": dir.join("E-101.pdf")}));
    assert!(failed, "{text}");
    let json_there = dir.join("theirs.json");
    std::fs::write(&json_there, "{}").expect("writes");
    let (text, failed) = b.tool("save_takeoff", json!({"path": json_there}));
    assert!(failed && text.contains("new file name"), "{text}");
    assert_eq!(
        std::fs::read_to_string(&theirs).expect("reads"),
        "the user's own"
    );

    // ...but one written earlier in the session is written again.
    let ours = dir.join("ours.csv");
    b.ok("export_csv", json!({"path": ours}));
    b.ok("export_csv", json!({"path": ours}));
    b.ok("export_accubid", json!({"path": ours}));
    let saved = dir.join("job.json");
    b.ok("save_takeoff", json!({"path": saved}));
    b.ok("save_takeoff", json!({"path": saved}));

    // Marked-up PDFs go only into a new or empty folder, or one they were written into
    // before: the folder the drawings are in has the user's files.
    let (text, failed) = b.tool("export_marked_pdf", json!({"folder": dir}));
    assert!(failed && text.contains("new folder"), "{text}");
    let (text, failed) = b.tool("export_marked_pdf", json!({"folder": theirs}));
    assert!(failed && text.contains("new folder"), "{text}");
    let empty = dir.join("empty");
    std::fs::create_dir_all(&empty).expect("makes a folder");
    b.ok("export_marked_pdf", json!({"folder": empty}));
    b.ok("export_marked_pdf", json!({"folder": empty}));
    b.ok("export_marked_pdf", json!({"folder": dir.join("new")}));

    // Names are one line of plain text.
    let (text, failed) = b.tool(
        "new_item",
        json!({"kind": "count", "name": "Receptacle\nTotal,999"}),
    );
    assert!(failed && text.contains("line breaks"), "{text}");
    let sheet = b.sheet();
    let (text, failed) = b.tool(
        "rename_sheet",
        json!({"sheet": sheet, "name": "E-101\r\nE-102"}),
    );
    assert!(failed && text.contains("line breaks"), "{text}");
    assert!(b.app.job.items.is_empty());
    assert_eq!(b.app.job.sheets[0].name, "E-101");
}

#[test]
fn sheets_are_added_read_revised_and_removed() {
    let mut b = Bench::new("sheets");
    let sheet = b.sheet();
    let dir = b._dir.clone();
    b.ok(
        "count_symbol",
        json!({"sheet": sheet, "rect": [48, 88, 62, 110], "name": "Receptacle"}),
    );
    let tags = b.ok("find_tags", json!({}));
    assert!(
        tags.contains("No tags") || tags.contains("found, most frequent first"),
        "{tags}"
    );
    let numbers = b.ok("read_sheet_numbers", json!({}));
    assert!(numbers.contains("\"name_now\":\"E-101\""), "{numbers}");

    // A second drawing: one symbol only. The count is looked for on it as it is added.
    let symbol = "0 0 10 10 re S 0 0 m 10 10 l S 5 0 m 5 -8 l S";
    let second = dir.join("E-102.pdf");
    std::fs::write(
        &second,
        pdf(
            400.0,
            300.0,
            "",
            &format!("q 1 0 0 1 80 100 cm {symbol} Q\n150 150 m 300 150 l S"),
        ),
    )
    .expect("writes");
    let added = b.ok("add_drawings", json!({"files": [second]}));
    assert!(added.contains("E-102"), "{added}");
    let two = b.app.job.sheets[1].id;
    for _ in 0..400 {
        b.app.poll();
        if !b.app.busy() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let count = b.app.job.items[0].id;
    assert_eq!(b.app.job.summary().count_total(count), 5);
    let twice = b.ok("find_drawn_twice", json!({}));
    assert!(
        twice.contains("No two sheets share column lines"),
        "{twice}"
    );

    // The first sheet's drawing as a revision of the second: its four symbols are counted there.
    let (text, failed) = b.tool("revision_changes", json!({"sheet": two}));
    assert!(failed && text.contains("not been replaced"), "{text}");
    let copy = dir.join("E-102-rev.pdf");
    std::fs::write(&copy, drawing()).expect("writes");
    let revised = b.ok("replace_with_revision", json!({"sheet": two, "file": copy}));
    assert!(revised.contains("\"total\":8"), "{revised}");
    let changes: Value =
        serde_json::from_str(&b.ok("revision_changes", json!({"sheet": two}))).expect("json");
    assert!(
        changes["places_changed"].as_u64().is_some_and(|n| n > 0),
        "{changes}"
    );

    b.ok("remove_sheet", json!({"sheet": two}));
    assert_eq!(b.app.job.sheets.len(), 1);
    assert_eq!(b.app.job.summary().count_total(count), 4);
}

/// The program run as Claude Code's tool server, with a home folder of its own to look for a
/// window's notice in.
fn bridge(home: &std::path::Path) -> std::process::Child {
    std::process::Command::new(env!("CARGO_BIN_EXE_estimate-app"))
        .arg(estimate_app::ai::BRIDGE_FLAG)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env_remove("STUBUP_MCP_PORT")
        .env_remove("STUBUP_MCP_TOKEN")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("the bridge starts")
}

/// With no window open the bridge still lists the tools, and says why a call can't be done.
#[test]
fn a_bridge_without_a_window_says_so() {
    let home = std::env::temp_dir().join(format!("stubup-ai-test-{}-nobody", std::process::id()));
    std::fs::create_dir_all(&home).expect("temp dir");
    let mut child = bridge(&home);
    let mut stdin = child.stdin.take().expect("stdin");
    for (id, method, params) in [
        (1, "initialize", json!({"protocolVersion": "2025-06-18"})),
        (2, "tools/list", json!({})),
        (
            3,
            "tools/call",
            json!({"name": "get_takeoff", "arguments": {}}),
        ),
        (4, "nonsense", json!({})),
    ] {
        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        )
        .expect("writes");
    }
    writeln!(
        stdin,
        "{}",
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
    )
    .expect("writes");
    drop(stdin);
    let out = child.wait_with_output().expect("finishes");
    let answers: Vec<Value> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).expect("json"))
        .collect();
    assert_eq!(answers.len(), 4, "{answers:?}");
    assert_eq!(answers[0]["result"]["serverInfo"]["name"], "StubUp");
    assert!(
        answers[1]["result"]["tools"]
            .as_array()
            .is_some_and(|t| t.len() > 40)
    );
    assert_eq!(answers[2]["result"]["isError"], true);
    assert!(
        answers[2]["result"]["content"][0]["text"]
            .as_str()
            .is_some_and(|t| t.contains("not open"))
    );
    assert_eq!(answers[3]["error"]["code"], -32601);
}

/// A bridge started by anyone finds the window from the notice it leaves, and when the window
/// has gone says so instead of hanging.
#[test]
fn a_bridge_finds_the_window_from_its_notice() {
    let mut b = Bench::new("notice");
    let (port, token) = b.app.ai.serve(None).expect("serving");
    let home = b._dir.join("home");
    std::fs::create_dir_all(home.join(".stubup")).expect("temp dir");
    std::fs::write(
        home.join(".stubup").join("mcp.json"),
        json!({"port": port, "token": token}).to_string(),
    )
    .expect("the notice");
    let mut child = bridge(&home);
    let mut stdin = child.stdin.take().expect("stdin");
    let mut lines = BufReader::new(child.stdout.take().expect("stdout")).lines();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        while let Some(Ok(line)) = lines.next() {
            let _ = tx.send(serde_json::from_str::<Value>(&line).expect("json"));
        }
    });
    let mut ask = |b: &mut Bench, id: u64, name: &str| -> Value {
        writeln!(stdin, "{}", json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": {}}})).expect("writes");
        for _ in 0..2000 {
            b.app.poll();
            if let Ok(answer) = rx.recv_timeout(Duration::from_millis(5)) {
                return answer;
            }
        }
        panic!("no answer to {name}");
    };
    let answer = ask(&mut b, 1, "get_takeoff");
    assert!(
        answer["result"]["content"][0]["text"]
            .as_str()
            .is_some_and(|t| t.contains("E-101")),
        "{answer}"
    );
    // With a wrong token the window hangs up, which reads as no window at all.
    std::fs::write(
        home.join(".stubup").join("mcp.json"),
        json!({"port": port, "token": "wrong"}).to_string(),
    )
    .expect("the notice");
    let mut stranger = bridge(&home);
    writeln!(stranger.stdin.take().expect("stdin"), "{}", json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "get_takeoff", "arguments": {}}})).expect("writes");
    let out = stranger.wait_with_output().expect("finishes");
    assert!(String::from_utf8_lossy(&out.stdout).contains("not open"));
    let _ = child.kill();
    let _ = child.wait();
}

/// The panel: opened from the toolbar, it offers to start Claude and lists what was done.
#[test]
fn the_panel_shows_what_claude_did() {
    let dir = std::env::temp_dir().join(format!("stubup-ai-panel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let file = dir.join("E-101.pdf");
    std::fs::write(&file, drawing()).expect("writes");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .build_eframe(move |cc| {
            let mut app = App::new();
            app.set_context(&cc.egui_ctx);
            app.add_files(&[file]);
            app
        });
    h.run_steps(3);
    assert!(h.query_by_label("Open Claude").is_none());
    h.get_by_label("Claude").click();
    h.run_steps(3);
    assert!(h.state().ai.open);
    h.get_by_label("Open Claude");
    h.get_by_label("Measure conduit");
    h.get_by_label("Nothing yet.");

    // A session connects and calls two tools, one of which fails.
    let ctx = h.ctx.clone();
    let (port, token) = h.state_mut().ai.serve(Some(ctx)).expect("serves");
    let mut out = connect(port, &token);
    let sheet = h.state().job.sheets[0].id;
    for (id, name, args) in [
        (1, "set_scale", json!({"scale": "1/8in=1ft"})),
        (
            2,
            "add_region",
            json!({"sheet": sheet, "rect": [0, 0, 0, 0], "kind": "exclude"}),
        ),
    ] {
        let call = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": args}});
        writeln!(out, "{call}").expect("sends");
    }
    for _ in 0..400 {
        h.run_steps(2);
        let log = &h.state().ai.log;
        if log.len() == 2 && log.iter().all(|e| e.done.is_some()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    h.run_steps(3);
    let app = h.state();
    assert!(app.ai.connected());
    assert!(
        matches!(app.ai.log[0].done, Some(Ok(_))),
        "{:?}",
        app.ai.log[0].done
    );
    assert!(
        matches!(app.ai.log[1].done, Some(Err(_))),
        "{:?}",
        app.ai.log[1].done
    );
    assert!(app.job.sheets[0].scale.is_some());
    h.get_by_label("connected");
    h.get_by_label("Scale 1/8in=1ft set on 1 sheet: 1 in on the sheet is 8.00 ft.");
    if let Some(shots) = std::env::var_os("TAKEOFF_SHOTS") {
        let image = h.render().expect("renders");
        image
            .save(PathBuf::from(shots).join("claude-panel.png"))
            .expect("saves");
    }
    // What it did is undone like any other edit.
    h.state_mut().undo();
    assert!(h.state().job.sheets[0].scale.is_none());
}

/// The whole way round with a real Claude Code session: `cargo test -p estimate-app --test ai
/// live -- --ignored --nocapture`. It needs Claude Code installed and signed in, and spends a
/// little of its allowance.
#[test]
#[ignore = "runs a real Claude Code session"]
fn live() {
    let mut b = Bench::new("live");
    let (port, token) = b.app.ai.serve(None).expect("serving");
    let config = json!({"mcpServers": {"stubup": {
        "command": env!("CARGO_BIN_EXE_estimate-app"),
        "args": [estimate_app::ai::BRIDGE_FLAG],
        "env": {"STUBUP_MCP_PORT": port.to_string(), "STUBUP_MCP_TOKEN": token},
    }}});
    let path = b._dir.join("mcp.json");
    std::fs::write(&path, config.to_string()).expect("writes the configuration");
    let request = format!(
        "Work on the takeoff open in StubUp. Look at the sheet with view_sheet. Then: set its \
        scale from what is written on it; add the symbol that repeats as a count item called \
        Receptacle; trace the L-shaped run into a length item called 3/4 in EMT, pulled with 3 \
        conductors and 10% waste; leave what is beyond the match line out of the count; and \
        count by hand, in a count item called Bar end, the two ends of the short line just \
        above the scale note. Then write the quantities to {dir}/quantities.csv and the \
        marked-up drawing into {dir}/marked, and finish with an estimate at $85 per receptacle \
        and $1.40 per foot of wire to order.",
        dir = b._dir.display()
    );
    let mut claude = std::process::Command::new("claude")
        .args([
            "-p",
            "--model",
            "sonnet",
            "--strict-mcp-config",
            "--mcp-config",
        ])
        .arg(&path)
        .args(["--allowedTools", "mcp__stubup", "--", &request])
        .current_dir(&b._dir)
        .stdin(std::process::Stdio::null())
        .spawn()
        .expect("Claude Code starts");
    let status = loop {
        b.app.poll();
        if let Some(status) = claude.try_wait().expect("waits") {
            break status;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    b.app.poll();
    for entry in &b.app.ai.log {
        println!("{} -> {:?}", entry.what, entry.done);
    }
    println!("{}", b.app.job.csv());
    assert!(status.success());
    let job = &b.app.job;
    assert!(job.sheets[0].scale.is_some(), "no scale was set");
    let count = job
        .items
        .iter()
        .find(|i| i.name == "Receptacle")
        .expect("the Receptacle item");
    assert_eq!(
        job.summary().count_total(count.id),
        3,
        "the count beyond the match line is in"
    );
    assert!(
        job.items.iter().any(|i| i
            .length()
            .is_some_and(|l| !l.runs.is_empty() && l.multiplier == 3.0)),
        "the run with its three conductors"
    );
    let hand = job
        .items
        .iter()
        .find(|i| i.name == "Bar end")
        .expect("the hand count");
    assert_eq!(
        job.summary().count_total(hand.id),
        2,
        "the ends counted by hand"
    );
    assert!(
        b._dir.join("quantities.csv").is_file(),
        "no CSV was written"
    );
    assert!(
        b._dir.join("marked").join("E-101-takeoff.pdf").is_file(),
        "no marked PDF"
    );
}

/// The quantities are kept between frames and tool calls, and worked out again when the
/// takeoff changes, by a tool or by undo.
#[test]
fn quantities_are_worked_out_again_only_when_the_takeoff_changes() {
    let mut b = Bench::new("cache");
    let sheet = b.sheet();
    let first = b.app.summary();
    assert!(std::sync::Arc::ptr_eq(&first, &b.app.summary()));
    let made: Value =
        serde_json::from_str(&b.ok("new_item", json!({"kind": "count", "name": "Box"})))
            .expect("json");
    b.ok(
        "add_marks",
        json!({"item": made["item"], "sheet": sheet, "points": [[100, 100], [200, 100]]}),
    );
    let now = b.app.summary();
    assert!(!std::sync::Arc::ptr_eq(&first, &now));
    assert_eq!(*now, b.app.job.summary());
    assert_eq!(now.counts.iter().map(|r| r.total).sum::<usize>(), 2);
    b.app.undo();
    assert_eq!(*b.app.summary(), b.app.job.summary());
}
