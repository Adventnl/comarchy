"""Exercise the installed Codex TUI and App Server with an isolated model fixture.

Run on Unix with Python 3.11+ and websockets 15+. Uses no real login or history.
"""

import asyncio
import contextlib
import fcntl
import http.server
import json
import os
import pathlib
import pty
import signal
import struct
import subprocess
import tempfile
import termios
import threading
import time
import uuid

from websockets.asyncio.client import unix_connect
from websockets.asyncio.server import unix_serve


A = "COMARCHY_A\n中文、かな、🙂"
B = "COMARCHY_B\n" + "Multiline paste: 日本語 中文 café\n" * 220
STEER = "COMARCHY_STEER"
QUESTION = "COMARCHY_STRUCTURED_QUESTION"
APPROVAL = "COMARCHY_COMMAND_APPROVAL"


def user_texts(request):
    return [
        part.get("text")
        for item in request.get("input", [])
        if item.get("role") == "user"
        for part in item.get("content", [])
        if part.get("type") == "input_text"
    ]


def check(condition, message):
    if not condition:
        raise RuntimeError(message)


async def wait_for(read, message):
    try:
        async with asyncio.timeout(20):
            while not (value := read()):
                await asyncio.sleep(0.03)
            return value
    except TimeoutError as error:
        raise RuntimeError(message) from error


class Fixture(http.server.BaseHTTPRequestHandler):
    requests = []
    request_lock = threading.Lock()

    def log_message(self, *_):
        pass

    def do_POST(self):
        if self.path != "/v1/responses":
            self.send_error(404)
            return
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        with self.request_lock:
            self.requests.append(body)
            number = len(self.requests)
        reply = f"LOCAL_FIXTURE_REPLY_{number}"
        response = {"id": f"resp_{number}", "status": "completed"}
        item = {
            "id": f"msg_{number}", "type": "message", "role": "assistant",
            "status": "completed",
            "content": [{"type": "output_text", "text": reply, "annotations": []}],
        }
        texts = user_texts(body)
        answered = any(entry.get("call_id") == "fixture-question" for entry in body["input"])
        if texts and texts[-1] == QUESTION and not answered:
            item = {
                "id": f"fc_{number}", "type": "function_call",
                "call_id": "fixture-question", "name": "request_user_input",
                "arguments": json.dumps({"questions": [{
                    "id": "choice", "header": "Choice", "question": "Choose an option for the probe.",
                    "isOther": True,
                    "options": [
                        {"label": "First", "description": "Use the first option."},
                        {"label": "Second", "description": "Use the second option."},
                    ],
                }]}),
            }
        if texts and texts[-1] == APPROVAL:
            item = {
                "id": f"fc_{number}", "type": "function_call",
                "call_id": "fixture-approval", "name": "exec_command",
                "arguments": json.dumps({
                    "cmd": "printf 'fixture approval probe\\n'",
                    "sandbox_permissions": "require_escalated",
                    "justification": "Exercise a command approval without changing files.",
                }),
            }
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()

        def event(kind, **data):
            payload = json.dumps({"type": kind, **data})
            self.wfile.write(f"event: {kind}\ndata: {payload}\n\n".encode())
            self.wfile.flush()

        with contextlib.suppress(BrokenPipeError, ConnectionResetError):
            event("response.created", response={"id": response["id"]})
            time.sleep(0.8)
            event("response.output_item.added", output_index=0, item={**item, "content": []})
            if item["type"] == "message":
                event("response.output_text.delta", item_id=item["id"], output_index=0,
                      content_index=0, delta=reply)
            event("response.output_item.done", output_index=0, item=item)
            event("response.completed", response={**response, "output": [item]})


def configure(base, port, cwd):
    home = base / "home"
    home.mkdir()
    trusted = "\n".join(f'[projects."{path}"]\ntrust_level = "trusted"' for path in cwd)
    home.joinpath("config.toml").write_text(f"""check_for_update_on_startup = false
model = "gpt-5.4"
model_provider = "fixture"
[model_providers.fixture]
name = "Fixture"
base_url = "http://127.0.0.1:{port}/v1"
env_key = "OPENAI_API_KEY"
wire_api = "responses"
requires_openai_auth = false
supports_websockets = false
[features]
default_mode_request_user_input = true
plugins = false
remote_plugin = false
{trusted}
""")
    return {
        **{name: os.environ[name] for name in ("HOME", "PATH", "SHELL", "TMPDIR") if name in os.environ},
        "CODEX_HOME": str(home), "OPENAI_API_KEY": "local-fixture",
        "TERM": "xterm-256color", "COLORTERM": "truecolor",
    }


class Terminal:
    def __init__(self, cwd, env, endpoint, upstream, operation=(), launch_args=(), remote=True):
        self.cwd, self.env, self.endpoint, self.upstream = cwd, env, endpoint, upstream
        self.operation = operation
        self.launch_args = launch_args
        self.remote = remote
        self.requests = {}
        self.events = []
        self.output = bytearray()
        self.thread = None
        self.settings = None
        self.answer_question = None

    async def relay(self, tui):
        async with unix_connect(str(self.upstream), proxy=None) as server:
            async def send():
                async for frame in tui:
                    message = json.loads(frame)
                    if message.get("method") in ("thread/start", "thread/resume", "thread/fork"):
                        if not message.get("params", {}).get("ephemeral"):
                            self.requests[message["id"]] = message["method"]
                    self.events.append(("sent", message))
                    await server.send(frame)

            async def receive():
                async for frame in server:
                    message = json.loads(frame)
                    if not message.get("method") and self.requests.pop(message.get("id"), None):
                        thread = message.get("result", {}).get("thread")
                        if thread and not thread.get("ephemeral"):
                            self.thread = thread
                            self.settings = message["result"]
                    self.events.append(("received", message))
                    if self.answer_question and message.get("method") == "item/tool/requestUserInput":
                        answers = self.answer_question(message["params"])
                        await server.send(json.dumps({"id": message["id"], "result": {"answers": answers}}))
                    else:
                        await tui.send(frame)

            tasks = [asyncio.create_task(send()), asyncio.create_task(receive())]
            await asyncio.wait(tasks, return_when=asyncio.FIRST_COMPLETED)
            for task in tasks:
                task.cancel()
            await asyncio.gather(*tasks, return_exceptions=True)

    async def __aenter__(self):
        if self.remote:
            self.listener = await unix_serve(self.relay, path=str(self.endpoint))
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.chdir(self.cwd)
            fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 30, 100, 0, 0))
            route = ("--remote", f"unix://{self.endpoint}") if self.remote else ("--no-daemon",)
            os.execvpe("codex", ["codex", *self.operation, *route, "-C", str(self.cwd),
                                 *self.launch_args], self.env)
        self.loop = asyncio.get_running_loop()
        self.loop.add_reader(self.fd, self.read)
        return self

    async def __aexit__(self, *_):
        self.loop.remove_reader(self.fd)
        os.close(self.fd)
        with contextlib.suppress(ProcessLookupError):
            os.kill(self.pid, signal.SIGTERM)
        await asyncio.to_thread(os.waitpid, self.pid, 0)
        if self.remote:
            self.listener.close()
            await self.listener.wait_closed()

    def read(self):
        try:
            data = os.read(self.fd, 65536)
        except OSError:
            data = b""
        if data:
            self.output.extend(data)
        else:
            self.loop.remove_reader(self.fd)

    async def ready(self):
        thread = await wait_for(lambda: self.thread, "TUI did not attach a thread")
        check(pathlib.Path(thread["cwd"]) == self.cwd, "TUI attached the wrong checkout")
        return thread["id"]

    def notification(self, method, thread_id):
        return next((message["params"] for direction, message in self.events
                     if direction == "received" and message.get("method") == method
                     and message.get("params", {}).get("threadId") == thread_id), None)


@contextlib.asynccontextmanager
async def app_server(path, env):
    path.unlink(missing_ok=True)
    process = await asyncio.create_subprocess_exec(
        "codex", "app-server", "--listen", f"unix://{path}", env=env,
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    try:
        await wait_for(path.exists, "App Server failed to open its Unix socket")
        yield
    finally:
        with contextlib.suppress(ProcessLookupError):
            process.terminate()
        try:
            await asyncio.wait_for(process.wait(), 3)
        except TimeoutError:
            process.kill()
            await process.wait()


async def rpc(ws, method, params, *, allow_error=False):
    token = str(uuid.uuid4())
    await ws.send(json.dumps({"method": method, "id": token, "params": params}))
    async with asyncio.timeout(15):
        while True:
            reply = json.loads(await ws.recv())
            if reply.get("id") == token and "method" not in reply:
                if allow_error and "error" in reply:
                    return None
                check("result" in reply, f"{method}: {reply.get('error')}")
                return reply["result"]


async def run(base, port):
    socket = base / "server"
    a, b = (base / label for label in ("a", "b"))
    untrusted = base / 'new "checkout".test'
    for cwd in (a, b, untrusted):
        cwd.mkdir()
        subprocess.run(["git", "init", "--quiet", str(cwd)], check=True)
    env = configure(base, port, (a, b))

    launch_args = (
        "--sandbox", "danger-full-access", "--ask-for-approval", "never",
        "--config", f'projects.{json.dumps(str(untrusted))}.trust_level="trusted"',
    )
    async with app_server(socket, env):
        async with unix_connect(str(socket), proxy=None) as config:
            await rpc(config, "initialize", {
                "clientInfo": {"name": "comarchy-probe", "version": "1"},
                "capabilities": {"experimentalApi": True},
            })
            await config.send('{"method":"initialized"}')
            before = await rpc(config, "config/read", {"cwd": str(untrusted)})
            check(str(untrusted) not in before["config"]["projects"], "Checkout was already trusted")
            await rpc(config, "config/batchWrite", {
                "edits": [{
                    "keyPath": f"projects.{json.dumps(str(untrusted))}.trust_level",
                    "value": "trusted", "mergeStrategy": "replace",
                }],
                "reloadUserConfig": True,
            })
        async with Terminal(untrusted, env, base / "empty.sock", socket, launch_args=launch_args) as empty:
            empty_id = await empty.ready()
            check(empty.settings["approvalPolicy"] == "never", "TUI did not start with approvals disabled")
            check(empty.settings["sandbox"]["type"] == "dangerFullAccess", "TUI did not start with full access")
            check(not pathlib.Path(empty.thread["path"]).is_file(),
                  "An empty TUI unexpectedly wrote a saved rollout")

    async with Terminal(untrusted, env, None, None, launch_args=launch_args, remote=False) as standalone:
        await wait_for(lambda: b"Ask Codex" in standalone.output, "Standalone Codex did not open")
        os.write(standalone.fd, b"Standalone fixture check")
        await asyncio.sleep(0.5)
        os.write(standalone.fd, b"\r")
        await wait_for(lambda: b"LOCAL_FIXTURE_REPLY_1" in standalone.output,
                       "Standalone Codex did not use the saved folder trust")

    async with (
        app_server(socket, env),
        Terminal(a, env, base / "a.sock", socket) as alpha,
        Terminal(b, env, base / "b.sock", socket) as bravo,
        unix_connect(str(socket), proxy=None) as observer,
    ):
        a_id, b_id = await asyncio.gather(alpha.ready(), bravo.ready())
        check(a_id != b_id, "Independent terminals shared a Codex thread")
        await rpc(observer, "initialize", {
            "clientInfo": {"name": "comarchy-probe", "version": "1"},
            "capabilities": {"experimentalApi": True},
        })
        await observer.send('{"method":"initialized"}')
        check(await rpc(observer, "thread/read", {"threadId": empty_id}, allow_error=True) is None,
              "An unused conversation was readable after App Server restart")
        start = await rpc(observer, "turn/start", {
            "threadId": a_id, "input": [{"type": "text", "text": A}],
        })
        turn = start["turn"]["id"]
        steered = await rpc(observer, "turn/steer", {
            "threadId": a_id, "expectedTurnId": turn, "input": [{"type": "text", "text": STEER}],
        })
        check(steered["turnId"] == turn, "Follow-up targeted another turn")
        paste = f"\x1b[200~{B}\x1b[201~".encode()
        await asyncio.to_thread(os.write, bravo.fd, paste)
        await asyncio.sleep(0.4)
        check(not any(direction == "sent" and message.get("method") == "turn/start"
                      for direction, message in bravo.events), "Paste submitted without Enter")
        os.write(bravo.fd, b"\r")

        a_started = await wait_for(lambda: alpha.notification("turn/started", a_id),
                                   "TUI A did not get its composer turn")
        check(a_started["turn"]["id"] == turn, "TUI A rendered a different turn")
        for terminal, thread_id in ((alpha, a_id), (bravo, b_id)):
            completed = await wait_for(lambda: terminal.notification("turn/completed", thread_id),
                                       "TUI did not receive turn completion")
            check(completed["turn"]["status"] == "completed", "Unexpected final turn status")
            check(terminal.notification("thread/status/changed", thread_id), "Missing status event")
        check(not bravo.notification("turn/started", a_id), "TUI B received a turn from TUI A")
        check(not alpha.notification("turn/started", b_id), "TUI A received a turn from TUI B")
        await wait_for(lambda: b"COMARCHY_A" in alpha.output and b"COMARCHY_B" in bravo.output,
                       "Prompts did not render in the owning terminal")
        check(b"COMARCHY_B" not in alpha.output and b"COMARCHY_A" not in bravo.output,
              "Prompts rendered in another terminal")
        messages = [user_texts(request) for request in Fixture.requests]
        check(any(A in texts and STEER in texts and B.rstrip() not in texts for texts in messages),
              "Composer text or active-turn follow-up changed before reaching the model")
        check(any(B.rstrip() in texts and A not in texts for texts in messages),
              "Bracketed multiline paste changed before reaching the model")
        history_filter = {
            "cwd": [str(a), str(b), *(str(base / f"repo-{i}") for i in range(48))],
            "sortKey": "updated_at",
            "limit": 1,
            "currentAccountOnly": True,
        }
        first = await rpc(observer, "thread/list", history_filter)
        check(len(first["data"]) == 1 and first["nextCursor"], "History did not return a cursor")
        second = await rpc(observer, "thread/list", {**history_filter, "cursor": first["nextCursor"]})
        check(len(second["data"]) == 1, "History did not return the second page")
        check({thread["id"] for page in (first, second) for thread in page["data"]} == {a_id, b_id},
              "History pages did not contain both saved conversations")
        filtered = await rpc(observer, "thread/list", {**history_filter, "cwd": [str(b)]})
        check([thread["id"] for thread in filtered["data"]] == [b_id],
              "Repository history returned a conversation from another directory")
        for thread_id in (a_id, b_id):
            saved = await rpc(observer, "thread/read", {"threadId": thread_id})
            check(saved["thread"]["id"] == thread_id and pathlib.Path(saved["thread"]["path"]).is_file(),
                  "A conversation with turns did not have a saved rollout")
        await verify_question(observer, alpha, bravo, a_id)
        await verify_visual_question(observer, bravo, b_id)
        await verify_approval(observer, alpha, bravo, a_id)

    async with app_server(socket, env):
        async with Terminal(a, env, base / "resume.sock", socket, ("resume", a_id)) as resumed:
            check(await resumed.ready() == a_id, "Resume opened a different thread")
            await wait_for(lambda: b"COMARCHY_A" in resumed.output, "Resume did not render saved history")
        async with Terminal(a, env, base / "fork.sock", socket, ("fork", a_id)) as forked:
            check(await forked.ready() != a_id, "Fork reused the original thread")
            await wait_for(lambda: b"COMARCHY_A" in forked.output, "Fork did not render inherited history")


async def verify_question(observer, alpha, bravo, thread_id):
    start = await rpc(observer, "turn/start", {
        "threadId": thread_id, "input": [{"type": "text", "text": QUESTION}],
        "collaborationMode": {"mode": "plan", "settings": {"model": "gpt-5.4"}},
    })
    turn_id = start["turn"]["id"]
    method = "item/tool/requestUserInput"
    await wait_for(lambda: alpha.notification(method, thread_id), "TUI A did not receive the question")
    check(not bravo.notification(method, thread_id), "TUI B received TUI A's question")
    await wait_for(lambda: "› 1. First".encode() in alpha.output,
                   "Structured question did not render")
    await wait_for(lambda: any(
        direction == "received" and message.get("method") == "thread/status/changed"
        and message["params"].get("threadId") == thread_id
        and "waitingOnUserInput" in message["params"]["status"].get("activeFlags", [])
        for direction, message in alpha.events
    ), "Structured user input did not set the waiting status")
    await asyncio.sleep(0.4)
    os.write(alpha.fd, b"\x1bOB")
    await wait_for(lambda: "› 2. Second".encode() in alpha.output,
                   "Arrow Down did not move the structured question selection")
    os.write(alpha.fd, b"\r")
    await wait_for(lambda: any(
        direction == "received" and message.get("method") == "turn/completed"
        and message["params"]["turn"]["id"] == turn_id
        for direction, message in alpha.events
    ), "Structured answer did not complete the turn")
    answers = [
        json.loads(item["output"]) for request in Fixture.requests for item in request["input"]
        if item.get("type") == "function_call_output" and item.get("call_id") == "fixture-question"
    ]
    check(answers == [{"answers": {"choice": {"answers": ["Second"]}}}],
          f"Arrow Down and Enter did not deliver exactly one selected answer: {answers}")


async def verify_visual_question(observer, terminal, thread_id):
    expected = {"choice": {"answers": ["Custom answer 日本語"]}}

    def answer(params):
        check(params.get("isBlocking") is False, "Codex did not send a queued question")
        check(params["questions"][0].get("isOther"), "Codex did not expose the custom answer option")
        return expected

    terminal.answer_question = answer
    start = await rpc(observer, "turn/start", {
        "threadId": thread_id, "input": [{"type": "text", "text": QUESTION}],
        "collaborationMode": {"mode": "default", "settings": {"model": "gpt-5.4"}},
    })
    turn_id = start["turn"]["id"]
    await wait_for(lambda: any(
        direction == "received" and message.get("method") == "turn/completed"
        and message["params"]["turn"]["id"] == turn_id
        and message["params"]["turn"]["status"] == "completed"
        for direction, message in terminal.events
    ), "The direct answer did not complete the turn")
    check(any(
        json.loads(item["output"]) == {"answers": expected}
        for request in Fixture.requests for item in request["input"]
        if item.get("type") == "function_call_output" and item.get("call_id") == "fixture-question"
    ), "Codex did not deliver the custom answer to the model")
    check(b"Choose an option for the probe." not in terminal.output,
          "The terminal opened a duplicate prompt")
    terminal.answer_question = None


async def verify_approval(observer, alpha, bravo, thread_id):
    start = await rpc(observer, "turn/start", {
        "threadId": thread_id, "input": [{"type": "text", "text": APPROVAL}],
        "approvalPolicy": "on-request", "approvalsReviewer": "user",
        "collaborationMode": {"mode": "default", "settings": {"model": "gpt-5.4"}},
    })
    turn_id = start["turn"]["id"]
    method = "item/commandExecution/requestApproval"
    await wait_for(lambda: alpha.notification(method, thread_id), "TUI A did not receive approval")
    check(not bravo.notification(method, thread_id), "TUI B received TUI A's approval")
    await wait_for(lambda: any(
        direction == "received" and message.get("method") == "thread/status/changed"
        and message["params"].get("threadId") == thread_id
        and "waitingOnApproval" in message["params"]["status"].get("activeFlags", [])
        for direction, message in alpha.events
    ), "Command approval did not set the waiting status")
    await rpc(observer, "turn/interrupt", {"threadId": thread_id, "turnId": turn_id})
    await wait_for(lambda: any(
        direction == "received" and message.get("method") == "turn/completed"
        and message["params"]["turn"]["id"] == turn_id
        and message["params"]["turn"]["status"] == "interrupted"
        for direction, message in alpha.events
    ), "Interrupt did not cancel the exact approval turn")


def main():
    service = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    worker = threading.Thread(target=service.serve_forever, daemon=True)
    worker.start()
    try:
        with tempfile.TemporaryDirectory(prefix="comarchy-probe-", dir="/tmp") as directory:
            asyncio.run(run(pathlib.Path(directory).resolve(), service.server_port))
    finally:
        service.shutdown()
        service.server_close()
    print("Verified Full Access and checkout trust, two independent Codex TUIs, status and turn routing, composer and steering, "
          "multiline Unicode PTY paste, terminal and direct structured answers, approval interruption, "
          "saved history, resume after restart, and fork.")


if __name__ == "__main__":
    main()
