//! Project the live worker transitions into the scheduling model.
use super::{Expect, POST, Subject};
use crate::{Result, compact, edits, once, split, unique};

fn span<'a>(source: &'a str, start: &str, end: &str) -> Result<&'a str> {
    Ok(split(split(source, start)?.1, end)?.0.trim())
}

fn merge(worker: &str) -> Result<String> {
    let block = span(
        worker,
        "fn merge_or_defer_work(",
        "\n}\n\nfn requests_substitute(",
    )?;
    let (_, body) = block.split_once(") {\n").ok_or("missing merge body")?;
    edits(
        body,
        &[
            (
                "current.cancel_token.cancel();",
                "canceled = Some(current.snapshot);",
            ),
            (
                "cancellations.complete(current.snapshot.id());",
                "leases = complete(leases, current.snapshot);",
            ),
            (
                "cancellations.complete(newer.snapshot.id());",
                "leases = complete(leases, newer.snapshot);",
            ),
            (
                "requests_substitute(current, &newer)",
                "requests_substitute(&current, &newer)",
            ),
            (
                "newer.snapshot.id() > current.snapshot.id()",
                "newer.snapshot > current.snapshot",
            ),
            ("*current = newer;", "current = newer;"),
            (
                "return;",
                "return Work { current, backlog, leases, canceled };",
            ),
            (
                "let deferred = std::mem::replace(current, newer);",
                "let deferred = current;\n        current = newer;",
            ),
            (
                "backlog.push_back(WorkMessage::Work(Box::new(deferred)));",
                "backlog = backlog.push(deferred);",
            ),
            (
                "backlog.push_back(WorkMessage::Work(Box::new(newer)));",
                "backlog = backlog.push(newer);",
            ),
        ],
    )
}

fn register(worker: &str) -> Result<String> {
    let block = span(
        worker,
        "fn register(&self, req: &WorkRequest) -> bool {",
        "fn cancel_older_than(",
    )?;
    edits(
        &compact(block),
        &[
            (
                "let mut entries = self.entries.lock().expect(\"cancellation registry lock\"); ",
                "",
            ),
            (
                "entries .values() .any(|entry| entry.covers_foreground_request(req))",
                "equivalent_observed",
            ),
            ("return false;", "return (false, old);"),
            (
                "entries.insert( req.snapshot.id(), CancellationEntry { token: req.cancel_token.clone(), package_root: req.package_root.clone(), focus: req.focus.clone(), foreground_view: foreground.then(|| req.snapshot.clone()), }, ); true }",
                "(true, old.insert(req.snapshot, req))",
            ),
        ],
    )
}

fn cancel(worker: &str, method: &str, end: &str) -> Result<String> {
    let block = span(
        worker,
        &format!("fn {method}(&self, request: &WorkRequest) {{"),
        end,
    )?;
    let block = compact(block);
    let guard = span(
        &block,
        "for (id, entry) in entries.iter() { if ",
        " { entry.token.cancel(); cancelled.push(*id); } } for id in cancelled { entries.remove(&id); } }",
    )?;
    once(
        guard,
        "*id < request.snapshot.id()",
        "entry.snapshot < request.snapshot",
    )
}

fn debounce(worker: &str) -> Result<String> {
    let block = span(worker, "match received {", "Ok(ScheduleMessage::Stop) =>")?;
    let body = edits(
        block,
        &[
            (
                "Ok(ScheduleMessage::Pending(req, deadline))",
                "PendingMessage::Pending(req, deadline)",
            ),
            (
                "Ok(ScheduleMessage::CancelOlderOrEqual(root, snapshot_id))",
                "PendingMessage::CancelOlderOrEqual(root, snapshot_id)",
            ),
            (
                "pending.insert(req.package_root.clone(), (req, deadline));",
                "pending = pending.insert(req.package_root, (req, deadline));",
            ),
            ("pending.remove(&root);", "pending = pending.remove(root);"),
        ],
    )?;
    let guard = unique(
        &body,
        r"pending\s*\.get\(&root\)\s*\.is_some_and\(\|\(req, _\)\| req\.snapshot\.id\(\) <= snapshot_id\)",
    )?;
    let body = once(
        &body,
        &guard[0],
        "pending.contains_key(root) && pending[root].0.snapshot <= snapshot_id",
    )?;
    Ok(format!("match message {{ {body} }}"))
}

fn finish(worker: &str) -> Result<String> {
    let block = span(
        worker,
        "let snapshot_id = req.snapshot.id();\n                let result = run_one_with_memos(req, &user_macro_memos);",
        "if stop_after_result {",
    )?;
    let body = edits(
        block,
        &[
            ("Some(result) =>", "Some(_) =>"),
            ("result_tx.send(result).is_err()", "!sent"),
            ("return;", "return leases;"),
        ],
    )?;
    let retire = "cancellations.complete(snapshot_id)";
    if body.matches(retire).count() != 2 {
        return Err("review result retirement".into());
    }
    Ok(body.replace(retire, "leases = complete(leases, snapshot_id)"))
}

fn check_callers(worker: &str, entry: &str) -> Result {
    let main = compact(entry);
    if main
        .matches("scheduler.complete(result.snapshot.id());")
        .count()
        != 2
    {
        return Err("review retiring work on receive and shutdown".into());
    }
    for code in [
        "recv(result_rx) -> r => { let result = r.expect(\"LSP analysis worker stopped before server shutdown\"); scheduler.complete(result.snapshot.id()); if let Some(root) = publish_worker_result(",
        "scheduler.complete(result.snapshot.id()); let _ = publish_worker_result(",
        "WorkPriority::Foreground if focus.is_some() => { scheduler.schedule_immediate_preserving_debounce(req) } WorkPriority::Foreground => scheduler.schedule_immediate(req),",
        "if !queued { return; } if let Some(focus) = &focus { state.mark_focused_scheduled(&focus.uri, &focus.file_path, snapshot_id); } else { state.mark_scheduled(&package_root, snapshot_id); }",
    ] {
        split(&main, code)?;
    }
    let work = compact(worker);
    for code in [
        "pub(crate) fn complete(&self, snapshot_id: SnapshotId) { self.cancellations.complete(snapshot_id); }",
        "if !self.cancellations.register(&req) { return false; } if cancel_pending {",
        "fn schedule_immediate(&self, req: WorkRequest) -> bool { self.schedule_immediate_inner(req, true) }",
        "fn schedule_immediate_preserving_debounce(&self, req: WorkRequest) -> bool { self.schedule_immediate_inner(req, false) }",
        "let _ = self.schedule_tx.send(ScheduleMessage::CancelOlderOrEqual( req.package_root.clone(), snapshot_id, ));",
        "let next = pending.iter().min_by_key(|(_, (_, deadline))| *deadline);",
        "if now >= *deadline { let root = root.clone(); let (req, _) = pending.remove(&root).expect(\"pending package\"); if work_tx.send(WorkMessage::Work(req)).is_err() {",
    ] {
        split(&work, code)?;
    }
    Ok(())
}

pub(super) fn verify(subject: &Subject, worker: &str, entry: &str) -> Result {
    check_callers(worker, entry)?;
    let mut template = subject.template("scheduling-proof.rs")?;
    let complete = compact(span(
        worker,
        "\n    fn complete(&self, snapshot_id: SnapshotId) {",
        "\n}\n\nimpl Scheduler {",
    )?);
    for (label, body) in [
        (
            "SUBSTITUTE",
            span(
                worker,
                "fn requests_substitute(left: &WorkRequest, right: &WorkRequest) -> bool {",
                "\n}\n\n#[cfg(test)]\nfn run_one(",
            )?
            .to_owned(),
        ),
        ("REGISTER", register(worker)?),
        ("DEBOUNCE", debounce(worker)?),
        (
            "PACKAGE_CANCEL",
            cancel(worker, "cancel_older_than", "fn cancel_older_focused(")?,
        ),
        (
            "FOCUSED_CANCEL",
            cancel(worker, "cancel_older_focused", "\n    fn complete(")?,
        ),
        ("MERGE", merge(worker)?),
        ("FINISH", finish(worker)?),
        ("RECEIVE", "complete(old, snapshot_id)".to_owned()),
        (
            "COMPLETE",
            once(
                &complete,
                "self.entries .lock() .expect(\"cancellation registry lock\") .remove(&snapshot_id); }",
                "leases.remove(snapshot_id)",
            )?,
        ),
    ] {
        template = once(&template, &format!("INSERT_{label}"), &body)?;
    }
    let flags = &[
        "--edition",
        "2024",
        "--crate-type=lib",
        "--triggers-mode",
        "silent",
    ];
    subject.verify("original", &template, flags, Expect::Verified(12))?;
    for (name, old, new) in [
        ("retire_before_receive", "if !sent {", "if true {"),
        (
            "failed_analysis_keeps_lease",
            "None => leases = complete(leases, snapshot_id),",
            "None => (),",
        ),
        (
            "receive_wrong_id",
            "    complete(old, snapshot_id)\n}",
            "    complete(old, 0)\n}",
        ),
        (
            "discard_deferred_root",
            "backlog = backlog.push(deferred);",
            "let _ = deferred;",
        ),
        (
            "cancel_parallel_root",
            "else { entry.snapshot < request.snapshot && entry.package_root == request.package_root }",
            "else { entry.snapshot < request.snapshot }",
        ),
        (
            "lose_pending_root",
            "pending = pending.insert(req.package_root, (req, deadline));",
            "pending = Map::empty().insert(req.package_root, (req, deadline));",
        ),
        (
            "duplicate_advances_lease",
            "return (false, old);",
            "return (false, old.insert(req.snapshot, req));",
        ),
    ] {
        subject.verify(name, &once(&template, old, new)?, flags, POST)?;
    }
    Ok(())
}
