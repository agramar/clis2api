# Security policy

## Reporting a vulnerability

Please do not open a public issue. Use **Report a vulnerability** on the [Security tab](https://github.com/agramar/clis2api/security) of the repository. Include the affected version or commit, the agent CLI and its version, your operating system, and steps to reproduce the problem. Remove tokens and account details first.

Fixes are made on the latest version of the `main` branch.

## Security model

Anyone who can call the API can run agents as the user account that started the server, use that account's CLI login, and read what those agents can read.

- Set `CLIS2API_TOKEN`, even when the server listens only on loopback. Without it, any local process can use the API. To block DNS rebinding from web pages, a server without a token accepts only requests whose `Host` is `localhost` or a loopback address.
- The server does not provide TLS. Use a TLS reverse proxy for access from another machine.
- Permission profiles are enforced by each CLI and are not an operating-system sandbox. The workspace is an initial directory, not a filesystem boundary.
- `trusted-tools` allows arbitrary command execution. Enable it only if you trust every API client and the content the agents read.
- Prompts and files can contain prompt injection. Run untrusted work in a container, a virtual machine or a separate user account.
