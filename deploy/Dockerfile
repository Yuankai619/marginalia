# syntax=docker/dockerfile:1
# Base images are pinned by digest: the same commit gives the same system. Take newer ones on purpose, with the tag.
FROM node:22-bookworm-slim@sha256:c88745c2d38bc82ba20d2bdfdb18423b1d2b8968dbcfc6dbae140044ed14b31e AS web
WORKDIR /src
RUN npm install --global pnpm@10.17.0
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml ./
COPY apps/web/package.json apps/web/
RUN pnpm install --frozen-lockfile --filter @marginalia/web
COPY apps/web apps/web
COPY scripts/list-files.mjs scripts/
# One build talks to the backend. The other is the read-only reader for exported courses, made for a placeholder
# address that server/marginalia/reader.py replaces, so the image needs no Node.js. Exports copy only the listed files.
RUN cd apps/web && pnpm exec tsc -b \
    && VITE_MARGINALIA_MODE=local pnpm exec vite build \
    && VITE_MARGINALIA_MODE=static VITE_BASE_PATH=/__MARGINALIA_BASE__/ pnpm exec vite build --outDir dist-static \
    && node /src/scripts/list-files.mjs dist-static

FROM ghcr.io/astral-sh/uv:0.13.3-python3.12-trixie-slim@sha256:717e09370920d9f72cffdb55584c237bbb97ae0a50f9f483b4f736af17c92018 AS server
ENV UV_LINK_MODE=copy UV_PYTHON_DOWNLOADS=never UV_COMPILE_BYTECODE=1
WORKDIR /app/server
COPY server/pyproject.toml server/uv.lock server/.python-version ./
RUN uv sync --frozen --no-dev --no-install-project

FROM python:3.12-slim-trixie@sha256:df5f432ededef71dda688441d1e57f631b2427541ac6cce5cf65da41745d3f76
RUN apt-get update \
    && apt-get install --yes --no-install-recommends \
        fonts-noto-cjk libreoffice-impress-nogui poppler-utils tini \
    && rm -rf /var/lib/apt/lists/*
COPY --from=server /app/server/.venv /app/server/.venv
# The Claude Code CLI ships inside claude-agent-sdk; the login check and the owner's login use the same binary.
RUN ln -s /app/server/.venv/lib/python3.12/site-packages/claude_agent_sdk/_bundled/claude /usr/local/bin/claude \
    && mkdir /data && chmod 0777 /data
# Our own code comes last, so keeping the previous version for a rollback costs a few MB, not a second image.
# Readable for any user, whatever the modes in the checkout: the service does not run as root.
COPY --chmod=u=rwX,go=rX --from=web /src/apps/web/dist /app/web
COPY --chmod=u=rwX,go=rX --from=web /src/apps/web/dist-static /app/web-static
COPY --chmod=u=rwX,go=rX deploy/healthcheck.py deploy/fetch_models.py /app/
COPY --chmod=u=rwX,go=rX server/marginalia /app/server/marginalia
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
    MARGINALIA_STATIC_DIST=/app/web-static \
    MARGINALIA_WHISPER_REVISION=0a363e9161cbc7ed1431c9597a8ceaf0c4f78fcf \
    MARGINALIA_SPEAKER_MODELS=/data/models/speakers \
    MARGINALIA_MODEL_DOWNLOADS=0 \
    MARGINALIA_ALLOWED_ORIGINS= \
    MARGINALIA_AUTH_PASSWORD_FILE=/data/auth/password
WORKDIR /data
USER 1000:1000
EXPOSE 8765
HEALTHCHECK --interval=30s --timeout=10s --start-period=60s --start-interval=2s --retries=3 CMD ["python", "-I", "/app/healthcheck.py"]
ENTRYPOINT ["tini", "--"]
CMD ["uvicorn", "marginalia.api:app", "--host", "0.0.0.0", "--port", "8765", "--no-server-header", "--timeout-graceful-shutdown", "10"]
