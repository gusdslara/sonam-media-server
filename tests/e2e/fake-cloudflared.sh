#!/bin/sh
# Stand-in for cloudflared in UI tests: answers --version, pretends to connect.
[ "$1" = --version ] && { echo 'cloudflared version 2026.1.0'; exit 0; }
echo 'INF Registered tunnel connection connIndex=0' >&2
echo 'INF |  https://teste-rapido.trycloudflare.com  |' >&2
exec sleep 600
