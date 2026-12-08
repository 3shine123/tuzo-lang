#!/usr/bin/env bash
# install.sh — build and install from the repository, or install a release bundle
# 用法：./install.sh [PREFIX] [SYSTEM_INC]
#   默认目录：Linux/Darwin → /opt/tuzo ；系统头文件 → /usr/local/include
# 检测系统语言，中文环境显示中文，其他环境显示英语
set -euo pipefail

BUNDLE="$(cd "$(dirname "$0")" && pwd)"

# ── 语言检测（中文 → zh，其他 → en） ──
LANG_OK="$(printf '%s\n%s\n%s\n' "${LC_ALL:-}" "${LC_MESSAGES:-}" "${LANG:-}")"
if printf '%s' "$LANG_OK" | grep -qiE 'zh|cn|chinese'; then
    I18N="zh"
else
    I18N="en"
fi

# ── 二进制名 ──
BIN="tuzoc"

# ── 默认安装前缀 ──
PREFIX="${1:-/opt/tuzo}"
SYSTEM_INC="${2:-/usr/local/include}"

# ── 文案 ──
if [ "$I18N" = "zh" ]; then
    MSG_TITLE="Tuzo 安装包"
    MSG_INSTALL_DIR="安装目录"
    MSG_LIB="静态库"
    MSG_INC="头文件"
    MSG_SYS_INC="系统头文件（Foundation / tuzo runtime）"
    MSG_SYS_INC_SKIP="无写入权限，跳过系统头文件安装（可用 sudo 重试）"
    MSG_DONE="安装完成"
    MSG_PATH="如需在 PATH 使用"
    MSG_UNINSTALL="卸载"
    MSG_COMP="Shell 补全（zsh/bash/fish）"
    MSG_COMP_DIR="补全脚本目录"
    MSG_COMP_ZSH="zsh 用户请把以下加到 ~/.zshrc"
    MSG_COMP_BASH="bash 用户请把以下加到 ~/.bashrc"
    MSG_COMP_FISH="fish 用户请把以下加到 ~/.config/fish/config.fish"
    MSG_AUTOCOMP="自动安装 Shell 补全"
    MSG_COMP_SKIP="跳过补全安装"
else
    MSG_TITLE="Tuzo Installer"
    MSG_INSTALL_DIR="Install directory"
    MSG_LIB="library"
    MSG_INC="headers"
    MSG_SYS_INC="System headers (Foundation / tuzo runtime)"
    MSG_SYS_INC_SKIP="no write permission, skipped (retry with sudo)"
    MSG_DONE="Installation complete"
    MSG_PATH="To use from PATH, run"
    MSG_UNINSTALL="Uninstall"
    MSG_COMP="Shell completions (zsh/bash/fish)"
    MSG_COMP_DIR="completion scripts directory"
    MSG_COMP_ZSH="zsh: add the following to ~/.zshrc"
    MSG_COMP_BASH="bash: add the following to ~/.bashrc"
    MSG_COMP_FISH="fish: add the following to ~/.config/fish/config.fish"
    MSG_AUTOCOMP="Auto-install shell completions"
    MSG_COMP_SKIP="completion install skipped"
fi

if [[ -f "$BUNDLE/Cargo.toml" && -f "$BUNDLE/crates/tuzoc/Cargo.toml" ]]; then
    ROOT="$BUNDLE"
    (
        cd "$ROOT"
        cargo build --release -p tuzoc --target-dir "$ROOT/target"
    )
    BUNDLE="$ROOT/target/release"
    TUZOC="$BUNDLE/tuzoc" "$ROOT/tools/build-foundation-lib.sh" "$ROOT/target/install-foundation"
    FOUNDATION_ARCHIVE="$ROOT/target/install-foundation/libtuzofoundation.a"
else
    FOUNDATION_ARCHIVE="$BUNDLE/libtuzofoundation.a"
fi

echo "==> ${MSG_TITLE} (${BIN})"
echo "    ${MSG_INSTALL_DIR}: $PREFIX"
echo "    ${MSG_SYS_INC}: $SYSTEM_INC"
echo ""

install -d "$PREFIX/bin" "$PREFIX/lib" "$PREFIX/include"

# 二进制
install -m 755 "$BUNDLE/$BIN" "$PREFIX/bin/tuzoc"

# 静态库
if [ -f "$BUNDLE/libtuzo.a" ]; then
    install -m 644 "$BUNDLE/libtuzo.a" "$PREFIX/lib/libtuzo.a"
    echo "    ${MSG_LIB}:  $PREFIX/lib/libtuzo.a"
fi

if [ -f "$FOUNDATION_ARCHIVE" ]; then
    install -m 644 "$FOUNDATION_ARCHIVE" "$PREFIX/lib/libtuzofoundation.a"
    echo "    ${MSG_LIB}:  $PREFIX/lib/libtuzofoundation.a"
    FOUNDATION_METADATA="${FOUNDATION_ARCHIVE%.a}"
    if [ -f "$FOUNDATION_METADATA.slots" ]; then
        install -m 644 "$FOUNDATION_METADATA.slots" "$PREFIX/lib/libtuzofoundation.slots"
    fi
    if [ -f "$FOUNDATION_METADATA.templates" ]; then
        sed 's|^root .*|root ../include|' "$FOUNDATION_METADATA.templates" \
            > "$PREFIX/lib/libtuzofoundation.templates"
    fi
fi

# 头文件（libVec<...>、runtime.h 等）
cp -r "$BUNDLE/include/." "$PREFIX/include/"
echo "    ${MSG_INC}:   $PREFIX/include/"

# 系统头文件：Foundation + tuzo runtime → 系统 include 目录
if [ "$SYSTEM_INC" != "$PREFIX/include" ] && [ -d "$BUNDLE/include/Foundation" ] && [ -d "$BUNDLE/include/tuzo" ]; then
    if mkdir -p "$SYSTEM_INC/Foundation" "$SYSTEM_INC/tuzo" 2>/dev/null; then
        cp -r "$BUNDLE/include/Foundation/." "$SYSTEM_INC/Foundation/"
        cp -r "$BUNDLE/include/tuzo/." "$SYSTEM_INC/tuzo/"
        echo "    ${MSG_SYS_INC}: $SYSTEM_INC/{Foundation,tuzo}/"
    else
        echo "    ${MSG_SYS_INC}: ${MSG_SYS_INC_SKIP}"
    fi
fi

echo ""
echo "========== ${MSG_DONE} =========="
echo "  binary:  $PREFIX/bin/tuzoc"
echo "  headers: $PREFIX/include/"
echo "  system:  $SYSTEM_INC/{Foundation,tuzo}/"

# ── Shell 补全：复制到 $PREFIX/share/tuzoc/completions/ ──
if [ -d "$BUNDLE/completions" ]; then
    install -d "$PREFIX/share/tuzoc/completions"
    cp -r "$BUNDLE/completions/." "$PREFIX/share/tuzoc/completions/"
    echo "  ${MSG_COMP}: $PREFIX/share/tuzoc/completions/"
fi

# ── 自动把补全脚本装进当前用户的 shell 并注册 ──
if [ -t 0 ] && [ -d "$PREFIX/share/tuzoc/completions" ]; then
    COMP_DIR="$PREFIX/share/tuzoc/completions"
    printf "\n==> %s\n" "$MSG_AUTOCOMP"
    if [ "$I18N" = "zh" ]; then
        printf "  是否自动安装补全到你的 shell？[Y/n] "
    else
        printf "  Auto-install completions into your shell? [Y/n] "
    fi
    read -r ans || true

    case "${ans:-y}" in
    y|Y|yes)
        # zsh：装进 ~/.zsh/completions/ 并写入 fpath
        if command -v zsh >/dev/null 2>&1; then
            ZCOMP="$HOME/.zsh/completions"
            mkdir -p "$ZCOMP"
            cp -f "$COMP_DIR/_tuzoc" "$ZCOMP/_tuzoc"
            ZRC="${ZDOTDIR:-$HOME}/.zshrc"
            if ! grep -qsF '# tuzoc zsh completion registration' "$ZRC"; then
                {
                    printf '\n'
                    printf '%s\n' '# tuzoc zsh completion registration'
                    printf '%s\n' 'if (( ! $+functions[compdef] )); then autoload -Uz compinit; compinit; fi'
                    printf '%s\n' 'autoload -Uz "$HOME/.zsh/completions/_tuzoc"'
                    printf '%s\n' 'compdef _tuzoc tuzoc'
                } >> "$ZRC"
            fi
            echo "  zsh: $ZCOMP/_tuzoc  (restart zsh or run: source ~/.zshrc)"
        fi

        # fish
        if command -v fish >/dev/null 2>&1; then
            FDIR="$HOME/.config/fish/completions.d"
            mkdir -p "$FDIR"
            cp -f "$COMP_DIR/tuzoc.fish" "$FDIR/tuzoc.fish"
            echo "  fish: $FDIR/tuzoc.fish"
        fi

        # bash
        if [ -n "${BASH_VERSION:-}" ] || command -v bash >/dev/null 2>&1; then
            BCOMP="$HOME/.bash_completion"
            mkdir -p "$BCOMP"
            cp -f "$COMP_DIR/tuzoc.bash" "$BCOMP/tuzoc.bash"
            if [ -f "$HOME/.bashrc" ]; then
                if ! grep -qF "tuzoc.bash" "$HOME/.bashrc"; then
                    echo "source \"$BCOMP/tuzoc.bash\"" >> "$HOME/.bashrc"
                fi
            fi
            echo "  bash: $BCOMP/tuzoc.bash"
        fi
        ;;
    *) echo "  ${MSG_COMP_SKIP}" ;;
    esac
fi

echo ""
echo "  ${MSG_PATH}: export PATH=\"$PREFIX/bin:\$PATH\""
echo "  ${MSG_UNINSTALL}: rm -rf $PREFIX"