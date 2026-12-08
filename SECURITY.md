# Security

Report suspected vulnerabilities privately through the maintainer's GitHub security channel, if enabled. If it is unavailable, ask the maintainer for a private channel without disclosing reproduction details in a public issue.

Pulse sends the selected prompts to the configured endpoint. Reports omit raw prompts and response text, but include endpoint and model identifiers and a non-cryptographic workload fingerprint. Review those fields before sharing a report; the fingerprint does not provide anonymity. Use an environment variable for bearer credentials. Pulse does not follow redirects, forward authorization to another host or send credentials on plaintext HTTP outside loopback. Authentication and TLS policy are not a replacement for trusting the endpoint.

The simulator only binds IPv4 loopback on an ephemeral port. The client limits concurrency, workload size, response size, frame size and request duration. Report import is limited to 64 MiB. HTML is escaped and makes no external resource requests; CSV quotes text that starts with spreadsheet formula characters.
