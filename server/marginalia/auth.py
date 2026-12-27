"""Single-owner login, for deployments that other people can reach.

Off unless MARGINALIA_AUTH_PASSWORD_FILE is set, so local development and the desktop app are unchanged. When it is
on, this is the outermost layer that sees course data: every path (pages, API, files, event streams, routes added
later) needs a session cookie, and only /login answers without one.

Sessions live next to the password file as HMACs keyed by the password. A crash or an update keeps the owner signed
in, the file cannot be replayed as a cookie, and changing the password ends every session.
"""

from __future__ import annotations

import asyncio
import hashlib
import hmac
import html
import json
import logging
import os
import secrets
import tempfile
import time
from collections import deque
from pathlib import Path
from urllib.parse import parse_qs, quote, urlsplit

from starlette.requests import ClientDisconnect, Request
from starlette.responses import HTMLResponse, JSONResponse, RedirectResponse, Response

log = logging.getLogger("uvicorn.error")

COOKIE = "marginalia_session"
IDLE_SECONDS = 24 * 3600
MAX_SECONDS = 7 * 24 * 3600
TOUCH_SECONDS = 60  # how often an active session is written back to disk
MAX_SESSIONS = 50
MAX_FAILURES = 10
FAILURE_WINDOW = 5 * 60
MAX_LOGIN_BODY = 4096
MIN_PASSWORD = 16
UNLOCK_SECONDS = 10 * 60  # how long a local unlock lasts (deploy/marginalia.sh unlock)
SAFE_METHODS = {"GET", "HEAD", "OPTIONS"}

# Every login arrives through the same tunnel or proxy address, so failures are counted for the whole service.
PAGE_HEADERS = {
    "Cache-Control": "no-store",
    "Content-Security-Policy": (
        "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'"
    ),
    "Referrer-Policy": "same-origin",
    "X-Frame-Options": "DENY",
}
PAGE = """<!doctype html>
<html lang="zh-TW">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>登入 Marginalia</title>
<style>
:root {{ color-scheme: light dark; }}
body {{ margin: 0; min-height: 100vh; display: grid; place-items: center; background: light-dark(#fcfcfa, #1b1c1b);
  color: light-dark(#1f2321, #eeeeea); font: 16px/1.5 system-ui, "Noto Sans TC", sans-serif; }}
form {{ width: min(20rem, calc(100vw - 3rem)); display: grid; gap: .75rem; }}
h1 {{ margin: 0 0 .5rem; font-size: 1.375rem; }}
label {{ font-size: .9375rem; font-weight: 500; }}
input, button {{ box-sizing: border-box; width: 100%; height: 2.75rem; border-radius: 6px; font: inherit; }}
input {{ padding: 0 .75rem; border: 1px solid light-dark(#8a918d, #767d79); background: transparent; color: inherit; }}
button {{ border: 0; background: #296b66; color: #fff; font-weight: 500; cursor: pointer; }}
:focus-visible {{ outline: 2px solid light-dark(#296b66, #7cc4bd); outline-offset: 2px; }}
p {{ margin: 0; color: light-dark(#a3281c, #ff9d8f); }}
</style>
</head>
<body>
<form method="post" action="/login">
<h1>登入 Marginalia</h1>
<label for="password">密碼</label>
<input id="password" name="password" type="password" autocomplete="current-password" required autofocus{invalid}>
{error}<input type="hidden" name="next" value="{next}">
<button>登入</button>
</form>
</body>
</html>
"""


def _next_path(value: str | None) -> str:
    """A same-site path to return to; anything that could leave the site becomes the home page."""
    if (
        not value or not value.startswith("/") or value.startswith("//") or "\\" in value
        or any(ord(char) < 32 for char in value) or urlsplit(value).path in {"/login", "/logout"}
    ):
        return "/"
    return value


def _login_page(target: str, error: str = "", status: int = 200, headers: dict[str, str] | None = None) -> Response:
    message = f'<p id="error" role="alert">{html.escape(error)}</p>\n' if error else ""
    invalid = ' aria-invalid="true" aria-describedby="error"' if error else ""
    body = PAGE.format(next=html.escape(target, quote=True), error=message, invalid=invalid)
    return HTMLResponse(body, status, headers={**PAGE_HEADERS, **(headers or {})})


class Sessions:
    def __init__(self, password: str, path: Path) -> None:
        self._key = password.encode()
        self._path = path
        self._items: dict[str, dict[str, float]] = {}
        self._stale = False  # the file still lists a session that was revoked
        try:
            saved = json.loads(path.read_text("utf-8"))
            self._items = {
                str(key): {"created": float(item["created"]), "seen": float(item["seen"])} for key, item in saved.items()
            }
        except (FileNotFoundError, ValueError, TypeError, KeyError, AttributeError):
            pass  # an unreadable session file only means signing in again

    def _id(self, token: str) -> str:
        return hmac.new(self._key, token.encode(), hashlib.sha256).hexdigest()

    def _save(self) -> bool:
        now = time.time()
        live = {key: item for key, item in self._items.items() if self._live(item, now)}
        newest = sorted(live, key=lambda key: live[key]["seen"], reverse=True)[:MAX_SESSIONS]
        self._items = {key: live[key] for key in newest}
        name = None
        try:
            fd, name = tempfile.mkstemp(prefix=".sessions-", dir=self._path.parent)  # created with mode 0600
            with os.fdopen(fd, "w", encoding="utf-8") as file:
                json.dump(self._items, file)
            os.replace(name, self._path)
        except OSError as exc:  # a full disk must not lock the owner out; sessions stay valid in memory
            log.warning("Cannot save sessions: %s", exc)
            if name:
                Path(name).unlink(missing_ok=True)
            return False
        self._stale = False
        return True

    @staticmethod
    def _live(item: dict[str, float], now: float) -> bool:
        return now - item["seen"] < IDLE_SECONDS and now - item["created"] < MAX_SECONDS

    def create(self) -> str:
        token = secrets.token_urlsafe(32)
        now = time.time()
        self._items[self._id(token)] = {"created": now, "seen": now}
        self._save()
        return token

    def valid(self, token: str | None, *, touch: bool = True) -> bool:
        item = self._items.get(self._id(token)) if token else None
        now = time.time()
        if item is None or not self._live(item, now):
            return False
        if touch and now - item["seen"] >= TOUCH_SECONDS:
            item["seen"] = now
            self._save()
        return True

    def revoke(self, token: str | None) -> bool:
        """End a session. False means it has ended here but would come back after a restart."""
        if token and self._items.pop(self._id(token), None) is not None:
            self._stale = True
        if self._stale and not self._save():
            try:  # deleting needs no space; at worst the other sessions sign in again after a restart
                self._path.unlink(missing_ok=True)
                self._stale = False
            except OSError as exc:
                log.warning("Cannot delete the saved sessions: %s", exc)
        return not self._stale


class Throttle:
    """Refuse every attempt, right or wrong, once the recent failures reach the limit.

    Anyone who can reach the port can cause that, so somebody with access to the server's files can create `unlock`:
    for a few minutes the right password is accepted anyway, and using it ends the block.
    """

    def __init__(self, unlock: Path) -> None:
        self._failures: deque[float] = deque()
        self._unlock = unlock

    def unlocked(self) -> bool:
        try:
            return time.time() - self._unlock.stat().st_mtime < UNLOCK_SECONDS
        except OSError:
            return False

    def reset(self) -> None:
        self._failures.clear()
        self._unlock.unlink(missing_ok=True)

    def retry_after(self) -> int:
        now = time.monotonic()
        while self._failures and now - self._failures[0] >= FAILURE_WINDOW:
            self._failures.popleft()
        if len(self._failures) < MAX_FAILURES:
            return 0
        return max(1, int(FAILURE_WINDOW - (now - self._failures[0])) + 1)

    def fail(self) -> None:
        self._failures.append(time.monotonic())


class AuthMiddleware:
    """Plain ASGI, not BaseHTTPMiddleware: uploads and event streams must pass through unbuffered."""

    def __init__(self, app, password: str, sessions_path: Path) -> None:
        self.app = app
        self._password = password.encode()
        self.sessions = Sessions(password, sessions_path)
        self.throttle = Throttle(sessions_path.with_name("unlock"))

    async def __call__(self, scope, receive, send) -> None:
        if scope["type"] == "lifespan":
            return await self.app(scope, receive, send)
        if scope["type"] != "http":  # no websocket routes exist; never let one bypass the login
            return await send({"type": "websocket.close", "code": 1008})
        request = Request(scope, receive)
        # Cookies on localhost are shared by every port, so SameSite alone does not stop another local page.
        if request.method not in SAFE_METHODS and request.headers.get("origin") != str(request.base_url).rstrip("/"):
            return await JSONResponse({"detail": "不允許此請求來源"}, 403)(scope, receive, send)
        path = scope["path"]
        if path == "/login":
            return await (await self._login(request))(scope, receive, send)
        token = request.cookies.get(COOKIE)
        if path == "/logout":
            return await self._logout(request, token)(scope, receive, send)
        if not self.sessions.valid(token):
            return await self._refuse(request)(scope, receive, send)
        await self._serve(scope, receive, send, token)

    async def _login(self, request: Request) -> Response:
        if request.method in {"GET", "HEAD"}:
            target = _next_path(request.query_params.get("next"))
            if self.sessions.valid(request.cookies.get(COOKIE)):
                return RedirectResponse(target, 303, headers={"Cache-Control": "no-store"})
            return _login_page(target)
        if request.method != "POST":
            return JSONResponse({"detail": "不支援的請求方式"}, 405, headers={"Allow": "GET, HEAD, POST"})
        body = b""
        try:
            async for chunk in request.stream():
                body += chunk
                if len(body) > MAX_LOGIN_BODY:
                    return JSONResponse({"detail": "登入資料過長"}, 413)
        except ClientDisconnect:
            return Response(status_code=400)
        form = parse_qs(body.decode("utf-8", "replace"), keep_blank_values=True)
        target = _next_path(form.get("next", [""])[0])
        given = form.get("password", [""])[0].encode()
        correct = hmac.compare_digest(hashlib.sha256(given).digest(), hashlib.sha256(self._password).digest())
        if wait := self.throttle.retry_after():
            if not (correct and self.throttle.unlocked()):
                minutes = -(-wait // 60)
                return _login_page(target, f"嘗試次數過多，請 {minutes} 分鐘後再試。", 429, {"Retry-After": str(wait)})
            self.throttle.reset()
        if not correct:
            self.throttle.fail()
            await asyncio.sleep(0.5)
            return _login_page(target, "密碼不正確。", 401)
        self.sessions.revoke(request.cookies.get(COOKIE))
        response = RedirectResponse(target, 303, headers={"Cache-Control": "no-store"})
        response.set_cookie(
            COOKIE, self.sessions.create(), max_age=MAX_SECONDS, path="/", httponly=True, samesite="strict",
            secure=request.url.scheme == "https",
        )  # fmt: skip
        return response

    def _logout(self, request: Request, token: str | None) -> Response:
        if request.method != "POST":
            return JSONResponse({"detail": "不支援的請求方式"}, 405, headers={"Allow": "POST"})
        if not self.sessions.revoke(token):  # keeps the cookie, so signing out again can finish the job
            detail = "已登出，但伺服器無法存檔，重新啟動後這次登入可能恢復有效。請釋出磁碟空間後再登出一次。"
            return JSONResponse({"detail": detail}, 500, headers={"Cache-Control": "no-store"})
        response = Response(status_code=204, headers={"Clear-Site-Data": '"cache"', "Cache-Control": "no-store"})
        response.delete_cookie(COOKIE, path="/", httponly=True, samesite="strict")
        return response

    @staticmethod
    def _refuse(request: Request) -> Response:
        path = request.url.path
        is_page = (
            request.method in {"GET", "HEAD"} and "text/html" in request.headers.get("accept", "")
            and not path.startswith(("/api/", "/files/"))
        )
        if is_page:
            target = path + (f"?{request.url.query}" if request.url.query else "")
            return RedirectResponse(f"/login?next={quote(target, safe='')}", 303, headers={"Cache-Control": "no-store"})
        return JSONResponse({"detail": "登入已過期，請在新分頁重新登入後再試一次"}, 401, headers={"Cache-Control": "no-store"})

    async def _serve(self, scope, receive, send, token: str | None) -> None:
        """Run the app; an open event stream ends once its session is signed out or expires."""
        streaming = ended = False

        async def guarded_send(message) -> None:
            nonlocal streaming, ended
            if ended:
                return
            if message["type"] == "http.response.start":
                headers = [(key.lower(), value) for key, value in message.get("headers", [])]
                streaming = any(key == b"content-type" and value.startswith(b"text/event-stream") for key, value in headers)
                names = {key for key, _ in headers}
                extra = [(b"x-frame-options", b"DENY"), (b"cache-control", b"private")]
                message = {**message, "headers": headers + [item for item in extra if item[0] not in names]}
            elif streaming and not self.sessions.valid(token, touch=False):
                ended = True
                message = {"type": "http.response.body", "body": b"", "more_body": False}
            await send(message)

        async def guarded_receive():
            return {"type": "http.disconnect"} if ended else await receive()

        await self.app(scope, guarded_receive, guarded_send)


def password_file() -> Path | None:
    value = os.environ.get("MARGINALIA_AUTH_PASSWORD_FILE")
    return Path(value) if value else None


def enabled() -> bool:
    return password_file() is not None


def install(app) -> None:
    """Put the login in front of everything already added to `app`. Refuses to start without a usable password."""
    path = password_file()
    if path is None:
        return
    try:
        password = path.read_text("utf-8").strip()
    except OSError as exc:
        raise RuntimeError("MARGINALIA_AUTH_PASSWORD_FILE cannot be read") from exc
    if len(password) < MIN_PASSWORD:
        raise RuntimeError(f"The login password must have at least {MIN_PASSWORD} characters")
    app.add_middleware(AuthMiddleware, password=password, sessions_path=path.with_name("sessions.json"))
