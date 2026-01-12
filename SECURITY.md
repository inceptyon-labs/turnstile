# Security Policy

## Reporting Security Vulnerabilities

If you discover a security vulnerability in Turnstile, please email [security contact needed] instead of using the public issue tracker. This allows us to address the issue before it becomes public knowledge.

Please include the following information when reporting:
- Description of the vulnerability
- Steps to reproduce (if applicable)
- Potential impact
- Any suggested fixes or mitigations

We take all security reports seriously and will work with you to understand and resolve the issue.

## Security Model

### Design Principles

Turnstile is designed with the following security principles:

1. **Client-side encryption**: Files are encrypted on your Mac before transfer using Age encryption
2. **LAN-only access**: The application only operates on local area networks, never exposing data to the internet
3. **Device-specific keys**: Encryption keys are derived from device identifiers and stored in macOS Keychain
4. **Atomic operations**: All file transfers use temporary files with verification before final placement
5. **Secure credential storage**: Passphrases are stored in macOS Keychain, never in plain text

### Threat Model

Turnstile protects against:
- **Unauthorized file access**: Files are encrypted at rest and in transit
- **Network interception**: Files encrypted before leaving your device; passphrase never transmitted
- **Unraid server compromise**: Even if the Unraid server is compromised, encrypted files remain secure
- **Man-in-the-middle attacks**: Checksum verification ensures file integrity

Turnstile does NOT protect against:
- **Physical device compromise**: If your Mac is compromised, encryption keys can be accessed
- **Unencrypted file transfers to untrusted networks**: The app is designed for LAN-only use
- **Local privilege escalation**: A process with root access could intercept encryption keys from Keychain

### Encryption Details

- **Algorithm**: Age (modern AEAD encryption)
- **Key storage**: macOS Keychain with device-specific identifiers
- **Passphrase handling**: Passphrases only exist in Keychain, never sent to frontend or logged
- **Database encryption**: SQLite database encrypted using SQLCipher with device-derived keys

### Data Handling

- **Temporary files**: All transfers use temporary files with `.offload_tmp` suffix
- **Verification**: SHA-256 checksums verified for all transfers (BLAKE3 optional)
- **Deletion**: Local files only deleted after successful verification in move mode
- **Catalog**: Catalog retains entries for files even if deleted on Unraid (for recovery)

## Recent Security Audits

All findings from the latest security audit have been addressed:

- ✅ Content Security Policy (CSP) enabled to prevent XSS
- ✅ Path traversal validation on all directory operations
- ✅ URL sanitization for SMB paths
- ✅ Database encryption with SQLCipher
- ✅ Rate limiting on sensitive operations
- ✅ Secure passphrase storage in Keychain
- ✅ Proper credential handling and validation

## Deployment Security

### For Self-Hosting

When deploying tusd on Unraid:

1. **Network isolation**: Only expose tusd on your LAN; do NOT make it accessible from the internet
2. **Authentication**: Implement authentication at the firewall/network level if needed
3. **HTTPS**: Use HTTPS in production environments
4. **Firewall rules**: Restrict access to known IP ranges or VLANs

### For macOS Application

- Keep Turnstile updated to receive security patches
- Use strong passphrases for encryption
- Regularly back up your Unraid configuration
- Do not disable CSP or security warnings

## Security Best Practices

1. **Passphrases**: Use strong, unique passphrases for encryption
2. **Network**: Only use Turnstile on trusted networks
3. **Backups**: Maintain encrypted backups of important data
4. **Updates**: Apply security updates promptly
5. **Monitoring**: Review file transfer logs for unusual activity

## Supported Versions

Only the latest version of Turnstile receives security updates. Users are encouraged to upgrade promptly when new versions are released.

## Dependencies

Turnstile uses well-maintained, security-conscious dependencies:

- **Age**: Audited encryption library (https://age-encryption.org)
- **SQLCipher**: Standard for encrypted SQLite databases
- **Tauri**: Rust-based framework with security-first design
- **Security Framework**: Official macOS Keychain integration

All dependencies are regularly reviewed for security vulnerabilities.

## Security Contact

For security inquiries, please contact:
- GitHub Security Advisory: https://github.com/inceptyon-labs/turnstile/security
- Direct email: [To be configured]

Thank you for helping keep Turnstile secure.
