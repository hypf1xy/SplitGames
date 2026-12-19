# Security Policy

## Reporting a Vulnerability
Please do not open a public issue for security bugs involving `split-netexec`, sudoers, or path handling.
Use GitHub Private Vulnerability Reporting (Security tab -> Report a vulnerability).

## Scope & Safety Notes
- `split-netexec` drops privileges to `SUDO_USER`/`SUDO_UID` (>= 1000, refusing root) before reading the env JSON with `O_NOFOLLOW`.
- Never grant NOPASSWD sudo to scripts writable by unprivileged users.
- This repository contains launcher/isolation scripts only: never commit game files, saves, `.dll`/`.so` binaries, or local IP logs.
