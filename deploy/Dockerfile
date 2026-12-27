# syntax=docker/dockerfile:1
FROM node:22-bookworm-slim AS web
WORKDIR /src
RUN npm install --global pnpm@10.17.0
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml ./
COPY apps/web/package.json apps/web/
RUN pnpm install --frozen-lockfile --filter @marginalia/web
COPY apps/web apps/web
# `pnpm build` makes the read-only static site; this one talks to the backend.
RUN cd apps/web && pnpm exec tsc -b && VITE_MARGINALIA_MODE=local pnpm exec vite build

FROM ghcr.io/astral-sh/uv:0.13.3-python3.12-trixie-slim AS server
ENV UV_LINK_MODE=copy UV_PYTHON_DOWNLOADS=never UV_COMPILE_BYTECODE=1
WORKDIR /app/server
COPY server/pyproject.toml server/uv.lock server/.python-version ./
RUN uv sync --frozen --no-dev --no-install-project

FROM python:3.12-slim-trixie
RUN apt-get update \
    && apt-get install --yes --no-install-recommends \
        fonts-noto-cjk libreoffice-impress-nogui poppler-utils tini \
    && rm -rf /var/lib/apt/lists/*
COPY --from=server /app/server/.venv /app/server/.venv
# The Claude Code CLI ships inside claude-agent-sdk; the login check and the owner's login use the same binary.
RUN ln -s /app/server/.venv/lib/python3.12/site-packages/claude_agent_sdk/_bundled/claude /usr/local/bin/claude \
    && mkdir /data && chmod 0777 /data
# Our own code comes last, so keeping the previous version for a rollback costs a few MB, not a second image.
COPY --from=web /src/apps/web/dist /app/web
COPY deploy/healthcheck.py /app/healthcheck.py
COPY server/marginalia /app/server/marginalia
ENV PATH=/app/server/.venv/bin:$PATH \
    PYTHONPATH=/app/server \
    PYTHONDONTWRITEBYTECODE=1 \
    PYTHONUNBUFFERED=1 \
    DISABLE_AUTOUPDATER=1 \
    HOME=/data/home \
    TMPDIR=/data/tmp \
    HF_HOME=/data/models \
    MARGINALIA_ROOT=/data \
    MARGINALIA_COURSES=/data/courses \
    MARGINALIA_WEB_DIST=/app/web \
    MARGINALIA_ALLOWED_ORIGINS= \
    MARGINALIA_AUTH_PASSWORD_FILE=/data/auth/password
WORKDIR /data
USER 1000:1000
EXPOSE 8765
HEALTHCHECK --interval=30s --timeout=10s --start-period=30s --retries=3 CMD ["python", "-I", "/app/healthcheck.py"]
ENTRYPOINT ["tini", "--"]
CMD ["uvicorn", "marginalia.api:app", "--host", "0.0.0.0", "--port", "8765", "--no-server-header", "--timeout-graceful-shutdown", "10"]
