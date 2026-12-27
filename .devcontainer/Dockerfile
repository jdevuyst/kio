# syntax=docker/dockerfile:1.7
#
# Kio dev container image.
#
# The image uses the same repository provisioning owner and native mise
# configuration as local development and hosted CI.
#
# Scope: linux/amd64 and linux/arm64, matching the publish workflow's
# multi-arch build.
#
# Layer ordering goes most-cacheable first (apt) and most-volatile
# last (specific pinned tool versions) so an unrelated tool bump
# invalidates the smallest tail of layers.

FROM mcr.microsoft.com/devcontainers/base:ubuntu-24.04 AS minimal

# Microsoft base ships: non-root `vscode` user with passwordless sudo,
# git, curl, gnupg, ca-certificates, build-essential, locale wiring,
# and the dev-container lifecycle entrypoint. We add only Kio-specific
# tooling below.

# ----- git safe.directory ---------------------------------------------
#
# Website jobs start as root (see USER below). The
# workspace mounted at `/__w/kio/kio` is owned by the runner host UID,
# not root. Modern git refuses to operate on a repo whose top-level
# dir is owned by a different user with "dubious ownership in
# repository". Allow tools running in this container to use the mounted
# checkout even when they invoke Git outside actions/checkout.

RUN git config --system --add safe.directory '*'

# ----- apt packages ---------------------------------------------------
#
# - xvfb: replace the `tests / vscode-e2e` workflow step
#   (`apt-get install xvfb`); @vscode/test-electron needs a virtual
#   display on headless Linux. Python and optional Cargo-backed tools
#   are installed through mise when selected, not through apt.

RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        xvfb \
    && rm -rf /var/lib/apt/lists/*

# ----- VS Code Electron and Firefox runtime libraries -----------------
#
# `@vscode/test-electron` (used by the editor check) downloads
# the upstream VS Code binary into the workspace and exec's it inside
# Xvfb. VS Code is an Electron app and links against the GUI stack
# below; the minimal devcontainer base ships almost none of these,
# so the test bin dies at startup with
# `libglib-2.0.so.0: cannot open shared object file`.
#
# Package list mirrors the `Depends:` of the official VS Code .deb
# (so installing the .deb on a clean Ubuntu would have pulled the
# same set). Pinning is to whatever noble ships — these are GUI
# libraries whose ABI is governed by Ubuntu's stability promises,
# not something we want to track in our own version-mirror list.

RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        libglib2.0-0t64 \
        libnss3 \
        libnspr4 \
        libgtk-3-0t64 \
        libgbm1 \
        libdrm2 \
        libxkbcommon0 \
        libxkbfile1 \
        libasound2t64 \
        libatk1.0-0t64 \
        libatk-bridge2.0-0t64 \
        libcups2t64 \
        libpango-1.0-0 \
        libcairo2 \
        libsecret-1-0 \
        libxss1 \
        libxshmfence1 \
        libxcb-dri3-0 \
        libxcomposite1 \
        libxdamage1 \
        libxext6 \
        libxfixes3 \
        libxrandr2 \
        libdbus-1-3 \
        libdbus-glib-1-2 \
        libxtst6 \
        fonts-liberation \
    && rm -rf /var/lib/apt/lists/*

# ----- mise-managed toolchains ---------------------------------------
#
# The image uses the minimal development profile. Language tools and helpers
# share the project root. Caller Cargo configuration remains in CARGO_HOME.
#
# The build-push workflow passes the GitHub token as a BuildKit secret
# so GitHub-backed release metadata can authenticate without baking a
# token into an image layer.

# Dev Containers can remap the editor UID and adjust files under its home.
ENV KIO_TOOLCHAINS_ROOT=/home/vscode/.toolchains \
    CARGO_HOME=/usr/local/cargo \
    BASH_ENV=/opt/kio-toolchain/activate.sh

RUN install -d -o vscode -g vscode /opt/kio-toolchain "$CARGO_HOME"
WORKDIR /opt/kio-toolchain
COPY .mise/ .mise/
COPY tools/toolchains tools/toolchains
COPY .devcontainer/activate.sh activate.sh
# Install as the editor user. BuildKit mounts take numeric IDs. Keep the
# registry, temporary launcher build and mise downloads out of the image.
USER vscode
ARG TARGETARCH
RUN --mount=type=bind,source=ci,target=/tmp/kio-ci-src \
    --mount=type=cache,id=kio-vscode-cache-$TARGETARCH,target=/home/vscode/.cache,uid=1000,gid=1000,sharing=locked \
    --mount=type=cache,id=kio-cargo-vscode-$TARGETARCH,target=/usr/local/cargo/registry,uid=1000,gid=1000,sharing=locked \
    --mount=type=secret,id=github_token,uid=1000,required=false \
    set -eu; \
    test "$(id -u)" = 1000; \
    cp -R /tmp/kio-ci-src ci; \
    if [ -f /run/secrets/github_token ]; then \
        export MISE_GITHUB_TOKEN="$(cat /run/secrets/github_token)"; \
    fi; \
    ci=$(CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 sh ci/bootstrap.sh); \
    "$ci" toolchain install --minimal; \
    "$ci" toolchain env --minimal --format=sh > /opt/kio-toolchain/environment.sh; \
    rm -rf -- ci "$KIO_TOOLCHAINS_ROOT/mise/cache"

USER root

# ----- interactive terminal guidance ---------------------------------
#
# VS Code / Codespaces terminals start after the workspace is mounted,
# so the sourced helper can discover the native launcher in the
# checkout and print the current impl selector list without duplicating
# it here. It is interactive-shell-only and self-suppresses after the
# first terminal for a given container user.

COPY .devcontainer/terminal-help.sh /usr/local/share/kio-devcontainer/terminal-help.sh
RUN set -eu; \
    chown root:root /opt/kio-toolchain /opt/kio-toolchain/environment.sh; \
    printf '%s\n' \
        '. /opt/kio-toolchain/activate.sh' \
        '[ -r /usr/local/share/kio-devcontainer/terminal-help.sh ] && . /usr/local/share/kio-devcontainer/terminal-help.sh' \
        > /etc/profile.d/kio-backend-extras.sh; \
    printf '\n%s\n%s\n' \
        '. /opt/kio-toolchain/activate.sh' \
        '[ -r /usr/local/share/kio-devcontainer/terminal-help.sh ] && . /usr/local/share/kio-devcontainer/terminal-help.sh' \
        >> /etc/bash.bashrc; \
    if [ -d /etc/zsh ]; then \
        printf '\n%s\n%s\n' \
            '. /opt/kio-toolchain/activate.sh' \
            '[ -r /usr/local/share/kio-devcontainer/terminal-help.sh ] && . /usr/local/share/kio-devcontainer/terminal-help.sh' \
            >> /etc/zsh/zshrc; \
    fi

# ----- vscode-kio extension (.vsix) -----------------------------------
#
# The publish workflow at `.github/workflows/devcontainer-publish.yml`
# builds the .vsix on its GHA runner (where vsce works in seconds —
# unlike inside Codespaces, where vsce v3's `package` step hangs)
# and copies it into the docker build context as `.devcontainer/kio.vsix`.
# The Codespaces / local-VS-Code lifecycle's `post-attach.sh` installs
# from `/opt/kio-extension/kio.vsix` rather than rebuilding the
# extension from source.

FROM minimal AS development
COPY .devcontainer/kio.vsix /opt/kio-extension/kio.vsix

# Pages and release website jobs need root to write GitHub's checkout
# mounts. Dev Containers and Codespaces use remoteUser: vscode for
# lifecycle hooks, editor processes and terminals.
USER root
