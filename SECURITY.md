# Security policy

VNCove runs visual novels in a sandbox to limit what a harmful one can do. No sandbox is a guarantee. The [threat model](docs/THREAT_MODEL.md) says what is blocked on each system and what isn’t.

## Supported versions

Fixes go into the latest release and `main`. Older releases don’t get them.

## Report a vulnerability

If you discover a potential security vulnerability in VNCove (such as sandbox escape, path traversal during archive decompression, or improper permission escalation), please report it responsibly:

1. **Do not create a public GitHub issue.**
2. Use GitHub’s [private vulnerability report](https://github.com/vncove/vncove/security/advisories/new). If you can’t use it, email [hellovncove@gmail.com](mailto:hellovncove@gmail.com).
3. Privately share the affected version, platform, minimal reproduction steps and impact. Remove usernames, paths, tokens and private titles. Do not attach games or personal saves.
