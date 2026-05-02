@AGENTS.md

---

# Claude-specific additions

## Documentation Lookup

**Always use Context7 MCP** for up-to-date documentation and versions of dependencies:

1. First resolve the library ID: `mcp__context7__resolve-library-id`
2. Then query docs: `mcp__context7__query-docs`

Key libraries to look up:
- **Tauri v2**: `/websites/v2_tauri_app` or `/tauri-apps/tauri-docs`
- **React**: Check Context7 for latest patterns
- **Rust crates**: Use crates.io or docs.rs directly

This ensures we use current APIs, not outdated patterns from training data.

## Code Quality

### Code Review Agent
After completing significant code changes, use the **code-reviewer** agent via Task tool:
```
Task tool with subagent_type="code-reviewer"
```
This catches issues with code quality, security vulnerabilities, and best practices before committing.

### Codex Review for Complex Tasks
For tough implementation tasks, architecture decisions, or debugging difficult issues, use the **/codex-review** skill:
```
/codex-review
```
This provides deep analysis using the Codex CLI MCP for thorough review of recent changes or specified files.

### When to Use Each
| Situation | Tool |
|-----------|------|
| Finished a feature/module | code-reviewer agent |
| Stuck on complex bug | /codex-review |
| Architecture decisions | /codex-review |
| Security-sensitive code | Both |
| Routine changes | code-reviewer agent |
