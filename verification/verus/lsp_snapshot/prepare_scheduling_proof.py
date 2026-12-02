"""Project live LSP scheduling transitions from worker.rs into Verus."""

from pathlib import Path
import re
import sys


def compact(text):
    return " ".join(text.split())


def change(text, old, new):
    if text.count(old) != 1:
        raise ValueError(f"review changed scheduling proof boundary: {old!r}")
    return text.replace(old, new)


def span(text, start, end):
    change(text, start, start)
    tail = text.split(start, 1)[1]
    change(tail, end, end)
    return tail.split(end, 1)[0].strip()


def merge_body(worker):
    body = span(worker, "fn merge_or_defer_work(", "\n}\n\nfn requests_substitute(")
    body = body.split(") {\n", 1)[1]
    for old, new in (
        ("current.cancel_token.cancel();", "canceled = Some(current.snapshot);"),
        ("cancellations.complete(current.snapshot.id());", "leases = complete(leases, current.snapshot);"),
        ("cancellations.complete(newer.snapshot.id());", "leases = complete(leases, newer.snapshot);"),
        ("requests_substitute(current, &newer)", "requests_substitute(&current, &newer)"),
        ("newer.snapshot.id() > current.snapshot.id()", "newer.snapshot > current.snapshot"),
        ("*current = newer;", "current = newer;"),
        ("return;", "return Work { current, backlog, leases, canceled };"),
        ("let deferred = std::mem::replace(current, newer);", "let deferred = current;\n        current = newer;"),
        ("backlog.push_back(WorkMessage::Work(Box::new(deferred)));", "backlog = backlog.push(deferred);"),
        ("backlog.push_back(WorkMessage::Work(Box::new(newer)));", "backlog = backlog.push(newer);"),
    ):
        body = change(body, old, new)
    return body


def register_body(worker):
    register = compact(span(worker, "fn register(&self, req: &WorkRequest) -> bool {", "fn cancel_older_than("))
    register = change(register, 'let mut entries = self.entries.lock().expect("cancellation registry lock"); ', "")
    register = change(register, "entries .values() .any(|entry| entry.covers_foreground_request(req))",
                      "equivalent_observed")
    register = change(register, "return false;", "return (false, old);")
    register = change(register, "entries.insert( req.snapshot.id(), CancellationEntry { "
                      "token: req.cancel_token.clone(), package_root: req.package_root.clone(), "
                      "focus: req.focus.clone(), foreground_view: foreground.then(|| req.snapshot.clone()), }, ); true }",
                      "(true, old.insert(req.snapshot, req))")
    return register


def cancellation_guard(worker, method, end):
    body = compact(span(worker, f"fn {method}(&self, request: &WorkRequest) {{", end))
    choice = span(body, "for (id, entry) in entries.iter() { if ",
                  " { entry.token.cancel(); cancelled.push(*id); } } "
                  "for id in cancelled { entries.remove(&id); } }")
    return change(choice, "*id < request.snapshot.id()", "entry.snapshot < request.snapshot")


def debounce_body(worker):
    body = span(worker, "match received {", "Ok(ScheduleMessage::Stop) =>")
    body = change(body, "Ok(ScheduleMessage::Pending(req, deadline))", "PendingMessage::Pending(req, deadline)")
    body = change(body, "Ok(ScheduleMessage::CancelOlderOrEqual(root, snapshot_id))",
                  "PendingMessage::CancelOlderOrEqual(root, snapshot_id)")
    body = change(body, "pending.insert(req.package_root.clone(), (req, deadline));",
                  "pending = pending.insert(req.package_root, (req, deadline));")
    body = change(body, "pending.remove(&root);", "pending = pending.remove(root);")
    guard = r"pending\s*\.get\(&root\)\s*\.is_some_and\(\|\(req, _\)\| req\.snapshot\.id\(\) <= snapshot_id\)"
    body, substitutions = re.subn(guard, "pending.contains_key(root) && pending[root].0.snapshot <= snapshot_id", body)
    if substitutions != 1:
        raise ValueError("review changed debounce lookup or ID cutoff")
    return "match message { " + body + " }"


def finishes_and_receives(worker, main):
    body = span(worker, "let snapshot_id = req.snapshot.id();\n"
                "                let result = run_one_with_memos(req, &user_macro_memos);",
                "if stop_after_result {")
    body = change(body, "Some(result) =>", "Some(_) =>")
    body = change(body, "result_tx.send(result).is_err()", "!sent")
    body = change(body, "return;", "return leases;")
    if body.count("cancellations.complete(snapshot_id)") != 2:
        raise ValueError("review result retirement")
    body = body.replace("cancellations.complete(snapshot_id)", "leases = complete(leases, snapshot_id)")
    receive = "scheduler.complete(result.snapshot.id());"
    if main.count(receive) != 2:
        raise ValueError("review result receive and shutdown receive")
    change(compact(main), 'recv(result_rx) -> r => { let result = r.expect("LSP analysis worker '
           'stopped before server shutdown"); ' + receive + " if let Some(root) = publish_worker_result(", "")
    change(compact(main), receive + " let _ = publish_worker_result(", "")
    change(compact(worker), "pub(crate) fn complete(&self, snapshot_id: SnapshotId) { "
           "self.cancellations.complete(snapshot_id); }", "")
    return body


def check_callers(worker, main):
    worker = compact(worker)
    main = compact(main)
    for code in (
        "if !self.cancellations.register(&req) { return false; } if cancel_pending {",
        "fn schedule_immediate(&self, req: WorkRequest) -> bool { self.schedule_immediate_inner(req, true) }",
        "fn schedule_immediate_preserving_debounce(&self, req: WorkRequest) -> bool { "
        "self.schedule_immediate_inner(req, false) }",
        "let _ = self.schedule_tx.send(ScheduleMessage::CancelOlderOrEqual( "
        "req.package_root.clone(), snapshot_id, ));",
        "let next = pending.iter().min_by_key(|(_, (_, deadline))| *deadline);",
        'if now >= *deadline { let root = root.clone(); let (req, _) = '
        'pending.remove(&root).expect("pending package"); if work_tx.send(WorkMessage::Work(req)).is_err() {',
    ):
        change(worker, code, "")
    for code in (
        "WorkPriority::Foreground if focus.is_some() => { scheduler.schedule_immediate_preserving_debounce(req) } "
        "WorkPriority::Foreground => scheduler.schedule_immediate(req),",
        "if !queued { return; } if let Some(focus) = &focus { "
        "state.mark_focused_scheduled(&focus.uri, &focus.file_path, snapshot_id); } else { "
        "state.mark_scheduled(&package_root, snapshot_id); }",
    ):
        change(main, code, "")


def main(repo, output):
    source = repo / "kio-rs/src/lsp"
    worker = (source / "worker.rs").read_text()
    entry = (source / "mod.rs").read_text()
    template = (Path(__file__).with_name("scheduling-proof.rs")).read_text()
    finish = finishes_and_receives(worker, entry)
    check_callers(worker, entry)
    for label, body in {
        "SUBSTITUTE": span(worker, "fn requests_substitute(left: &WorkRequest, right: &WorkRequest) -> bool {",
                           "\n}\n\n#[cfg(test)]\nfn run_one("),
        "REGISTER": register_body(worker),
        "DEBOUNCE": debounce_body(worker),
        "PACKAGE_CANCEL": cancellation_guard(worker, "cancel_older_than", "fn cancel_older_focused("),
        "FOCUSED_CANCEL": cancellation_guard(worker, "cancel_older_focused", "\n    fn complete("),
        "MERGE": merge_body(worker),
        "FINISH": finish,
        "RECEIVE": "complete(old, snapshot_id)",
        "COMPLETE": change(compact(span(worker, "\n    fn complete(&self, snapshot_id: SnapshotId) {",
                                        "\n}\n\nimpl Scheduler {")),
                           'self.entries .lock() .expect("cancellation registry lock") .remove(&snapshot_id); }',
                           "leases.remove(snapshot_id)"),
    }.items():
        template = change(template, "INSERT_" + label, body)
    output.mkdir(parents=True, exist_ok=True)
    (output / "original.rs").write_text(template)
    for name, old, new in (
        ("retire_before_receive", "if !sent {", "if true {"),
        ("failed_analysis_keeps_lease", "None => leases = complete(leases, snapshot_id),", "None => (),"),
        ("receive_wrong_id", "    complete(old, snapshot_id)\n}", "    complete(old, 0)\n}"),
        ("discard_deferred_root", "backlog = backlog.push(deferred);", "let _ = deferred;"),
        ("cancel_parallel_root", "else { entry.snapshot < request.snapshot && entry.package_root == request.package_root }",
         "else { entry.snapshot < request.snapshot }"),
        ("lose_pending_root", "pending = pending.insert(req.package_root, (req, deadline));",
         "pending = Map::empty().insert(req.package_root, (req, deadline));"),
        ("duplicate_advances_lease", "return (false, old);", "return (false, old.insert(req.snapshot, req));"),
    ):
        (output / (name + ".rs")).write_text(change(template, old, new))


if __name__ == "__main__":
    main(*map(Path, sys.argv[1:]))
