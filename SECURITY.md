# Security policy

## Reporting a vulnerability

Please report vulnerabilities privately through
[GitHub private vulnerability reporting](https://github.com/ollie-shop/discovery/security/advisories/new).
Don't open a public issue, discussion or pull request.

Include what you can:

- the version (`discovery --version`), OS and install method;
- the profile and command, or a minimal profile or page that reproduces the problem;
- what an attacker can do, and what they need first.

Redact store data, screenshots and analytics from run directories before you attach them, and
never send real secrets or customer data.

We aim to acknowledge reports within five business days and to keep you updated until the
issue is fixed or declined. We credit reporters in the advisory unless you ask us not to.

## Supported versions

discovery is alpha. Only the latest release gets security fixes.

## Scope

In scope: the code in this repository, which covers the `discovery` binary, its crates, the
open profiles and knowledge packs, and the integrations. Examples:

- getting past the transaction guard, so that a run places an order, types payment data or logs
  in;
- secrets, such as API keys or bypass headers, leaking into transcripts, events, reports or
  child processes that shouldn't get them;
- page content or data rows (prompt injection) making an agent act outside its tools' limits,
  or fabricate evidence that passes the checks;
- path traversal or unexpected file access through profiles, `--out` or SQL;
- release artifacts or the build supply chain.

Out of scope:

- vulnerabilities in the stores or analytics tools you point discovery at; report those to
  their owners;
- what a profile you chose to install does: profiles can run programs and MCP servers, so treat
  a third-party profile like any code you run;
- Ollie's commercial products and services, which this policy doesn't cover.

## Safe harbor

We won't take action against good-faith research that follows this policy, avoids harm to
users and third-party stores, and gives us reasonable time to fix the problem before
disclosure.
