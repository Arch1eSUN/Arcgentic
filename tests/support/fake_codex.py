#!/usr/bin/env python3
"""Stands in for both the `codex` program and the ChatGPT app.

`app-server` answers like the real one, including its traps: settings given to
thread/start are lost unless they are written again, and a message queued by the
process that created the session never runs. Settings can only be written by a
process that created or resumed the session, and once the app has run a session
nobody else can resume it. Any other call is a link that the app opens; waking a session runs `worker.sh` as the model would work. Once the
user has stopped a session, its queue waits for `resume <session>`, the app's button.
An archived session, one whose record is in archived_sessions, takes no messages
and cannot be copied.
Threads in fake.json may carry createdAt, projectId and archived, as thread/list reports them.
Called as `osascript -e ...`, it writes the notification to notes.log instead of showing it.
"""
import json, os, pathlib, subprocess, sys, time, uuid

HOME = pathlib.Path(os.environ["CODEX_HOME"])
STATE = HOME / "fake.json"


def load():
    return json.loads(STATE.read_text())


def save(state):
    STATE.write_text(json.dumps(state))


def record(thread, kind, payload):
    folder = HOME / "sessions/2026/12/24"
    folder.mkdir(parents=True, exist_ok=True)
    with open(folder / f"rollout-2026-12-24T00-00-00-{thread}.jsonl", "a") as f:
        f.write(json.dumps({"type": kind, "payload": payload}) + "\n")


def archived(thread):
    return HOME / f"archived_sessions/rollout-2026-12-24T00-00-00-{thread}.jsonl"


def event(thread, payload):
    record(thread, "event_msg", payload)


def sandbox(t):
    if t["permissions"] == ":workspace":
        return "workspace", t["roots"]
    return ("read" if t["permissions"] == ":read-only" else "danger"), []


def serve():
    created, loaded = set(), set()

    def handle(method, p):
        state = load()
        if method == "project/list":
            return {"data": state["projects"], "nextCursor": None}
        if method == "project/create":
            made = {"id": str(uuid.uuid4()), "name": p["name"], "roots": p["roots"]}
            state["projects"].append(made)
            save(state)
            return {"project": made}
        if method == "model/list":
            efforts = [{"reasoningEffort": e} for e in ("low", "medium")]
            return {"data": [{"id": m, "model": m, "isDefault": m == "m", "defaultReasoningEffort": "low",
                              "supportedReasoningEfforts": efforts} for m in ("m", "strong")]}
        if method == "thread/list":
            if (HOME / "no-list").exists():
                raise ValueError("thread/list is gone")
            # Newest first and one per page, to prove that every page is read.
            rows = sorted(((t.get("createdAt", 0), i, t) for i, t in state["threads"].items()
                           if t.get("projectId") == p["projectId"]
                           and t.get("archived", False) == bool(p.get("archived"))), reverse=True)
            at = int(p.get("cursor") or 0)
            page = [{"id": i, "name": t.get("name"), "createdAt": made} for made, i, t in rows[at:at + 1]]
            return {"data": page, "nextCursor": str(at + 1) if at + 1 < len(rows) else None}
        if method in ("thread/start", "thread/fork"):
            if (HOME / "no-fork").exists() and method == "thread/fork":
                raise ValueError("cannot fork")
            if method == "thread/fork" and archived(p["threadId"]).exists():
                raise ValueError(f"session {p['threadId']} is archived")
            thread = str(uuid.uuid4())
            created.add(thread)
            loaded.add(thread)
            state["threads"][thread] = {
                "cwd": p["cwd"], "roots": p.get("runtimeWorkspaceRoots", []), "queue": [],
                "model": "default", "effort": "ultra", "permissions": ":danger-full-access",
                "approvalPolicy": "never", "approvalsReviewer": "user", "createdAt": int(time.time()),
            }
            if method == "thread/start":
                state["threads"][thread]["projectId"] = p["projectId"]
            else:
                source = state["threads"][p["threadId"]]
                state["threads"][thread].update(projectId=source.get("projectId"), copyOf=p["threadId"])
                folder = HOME / "sessions/2026/12/24"
                for line in open(folder / f"rollout-2026-12-24T00-00-00-{p['threadId']}.jsonl"):
                    record(thread, **{"kind": (r := json.loads(line))["type"], "payload": r["payload"]})
            save(state)
            return {"thread": {"id": thread}}
        if method == "thread/delete":
            del state["threads"][p["threadId"]]
            save(state)
            return {}
        t = state["threads"][p["threadId"]]
        if method.startswith("thread/queue/") and archived(p["threadId"]).exists():
            raise ValueError(f"session {p['threadId']} is archived")
        if method == "thread/name/set":
            t["name"] = p["name"]
        elif method == "thread/settings/update":
            if p["threadId"] not in loaded:
                raise ValueError(f"thread not found: {p['threadId']}")
            if not (HOME / "loses-settings").exists():
                t.update({k: v for k, v in p.items() if k != "threadId"})
        elif method == "thread/resume":
            if t.get("open"):
                raise ValueError(f"thread {p['threadId']} already has an active writer")
            loaded.add(p["threadId"])
            kind, roots = sandbox(t)
            names = {"workspace": "workspaceWrite", "read": "readOnly", "danger": "dangerFullAccess"}
            return {"model": t["model"], "reasoningEffort": t["effort"], "cwd": t["cwd"],
                    "approvalPolicy": t["approvalPolicy"], "approvalsReviewer": t["approvalsReviewer"],
                    "sandbox": {"type": names[kind], "writableRoots": roots}}
        elif method == "thread/queue/add":
            if p["threadId"] in created:
                raise ValueError("the turn started here and dies with this process")
            t["queue"].append([p["clientUserMessageId"], p["input"][0]["text"]])
        elif method == "thread/unarchive":
            file = archived(p["threadId"])
            file.rename(HOME / "sessions/2026/12/24" / file.name)
        elif method == "thread/queue/list":
            return {"data": [{"id": "q-" + ref, "clientUserMessageId": ref} for ref, _ in t["queue"]],
                    "nextCursor": None}
        elif method == "thread/queue/delete":
            t["queue"] = [m for m in t["queue"] if "q-" + m[0] != p["queuedSubmissionId"]]
        else:
            raise ValueError(f"unknown method {method}")
        save(state)
        return {}

    for line in sys.stdin:
        m = json.loads(line)
        if "id" not in m:
            continue
        try:
            answer = {"result": {} if m["method"] == "initialize" else handle(m["method"], m["params"])}
        except Exception as e:
            answer = {"error": {"code": -1, "message": repr(e)}}
        print(json.dumps({"id": m["id"], **answer}), flush=True)


def wake(thread):
    state = load()
    t = state["threads"][thread]
    if t.get("paused"):
        return
    queue, t["queue"], t["open"] = t["queue"], [], True
    save(state)
    kind, roots = sandbox(t)
    names = {"workspace": "workspace-write", "read": "read-only", "danger": "danger-full-access"}
    for reference, text in queue:
        event(thread, {"type": "task_started", "turn_id": reference})
        record(thread, "turn_context", {
            "model": t["model"], "effort": t["effort"], "cwd": t["cwd"],
            "approval_policy": t["approvalPolicy"],
            "sandbox_policy": {"type": names[kind],
                               "writable_roots": roots + ["/private/tmp"] if roots else []}})
        event(thread, {"type": "item_completed", "item": {
            "type": "UserMessage", "client_id": reference,
            "content": [{"type": "text", "text": text}]}})
        worker = HOME / "worker.sh"
        if not worker.exists():
            continue  # keeps running until the test ends the turn itself
        done = subprocess.run(["/bin/sh", str(worker)], cwd=(roots or [t["cwd"]])[0],
                              env={**os.environ, "MESSAGE": text, "TITLE": t.get("name", "")},
                              capture_output=True, text=True)
        said = HOME / "user-says"
        if said.exists():
            event(thread, {"type": "item_completed", "item": {
                "type": "UserMessage", "client_id": "typed in the app",
                "content": [{"type": "text", "text": said.read_text()}]}})
            said.unlink()
        if done.returncode == 9:
            event(thread, {"type": "turn_aborted", "reason": "interrupted"})
            state = load()
            state["threads"][thread]["paused"] = True
            save(state)
        else:
            event(thread, {"type": "task_complete", "last_agent_message": done.stdout + done.stderr})


if sys.argv[1] == "app-server":
    serve()
elif sys.argv[1] == "-l":  # osascript, asked whether the app has a window
    print("false" if (HOME / "no-window").exists() else "true")
elif sys.argv[1] == "-e":
    with open(HOME / "notes.log", "a") as f:
        f.write(" | ".join(sys.argv[-2:]) + "\n")
elif sys.argv[1] == "resume":
    state = load()
    del state["threads"][sys.argv[2]]["paused"]
    save(state)
    wake(sys.argv[2])
else:
    link = sys.argv[-1]
    with open(HOME / "links.log", "a") as f:
        f.write(link + "\n")
    if link.startswith("codex://threads/wake/") and not (HOME / "app-is-deaf").exists():
        wake(link.rsplit("/", 1)[1])
