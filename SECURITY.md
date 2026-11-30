# Security policy

## Reporting
Please do not publish exploitable vulnerabilities, credentials, or sensitive logs in public issues. Report suspected vulnerabilities privately to the DreamCo organization maintainers through GitHub's repository security reporting feature, if enabled. If private reporting is unavailable, contact an organization owner through an established private channel and include only the minimum details needed to coordinate a response.

## Supported versions
Until the project publishes a supported release policy, no release should be assumed production-supported.

## Security expectations
- No secrets in source control, logs, fixtures, or examples.
- Review dependencies, licenses, provenance, and vulnerabilities before adoption.
- Use least privilege and short-lived credentials.
- Do not run untrusted code or load unverified plugins/models in privileged processes.
- Keep hardware and industrial-control integrations simulation-only unless a separate safety review authorizes physical operation.
