# Security policy

openSkydive is under active development. Use it only on a desktop you control.
Start in Guide or Dry-run, and leave provider screenshot sharing and Live
microphone input off unless the task needs them.

## Report a vulnerability

Use GitHub's **Security → Report a vulnerability** if private reporting is
available. Otherwise, open a public issue asking maintainers for a private
channel, without including the vulnerability details.

In a private report, include the commit or version, OS, operating mode,
affected boundary, and minimal steps using synthetic data or a disposable
document. Do not send real keys, unredacted desktop captures, audio, or
personal data. In particular, report any bypass of a confirmation, stale
target check, stop, sensitive-field guard, or media sharing control.

## Boundaries

The assistant uses a versioned, authenticated loopback connection to its
local brain. Provider output is untrusted: the desktop validates target,
mode, freshness and approval before sending input. Stop revokes pending work
but cannot undo input already sent. Elevated windows and protected UI controls
are not supported targets. Pixel captures are not scrubbed for secrets; see
[Privacy](PRIVACY.md).
