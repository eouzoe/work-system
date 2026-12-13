#!/bin/sh
# rustc wrapper: use sccache when present, fall back to plain rustc.
# Product cargo config points here so a machine without sccache still
# builds (slower, never broken) and CI needs no sccache install step.
if [ "${WS_NO_SCCACHE:-0}" = "1" ]; then
    exec "$@"
fi
if command -v sccache >/dev/null 2>&1; then
    exec sccache "$@"
fi
exec "$@"
