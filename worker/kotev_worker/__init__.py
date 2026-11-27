"""KotevIQ parsing worker.

A sidecar the Rust core starts and talks to over stdin and stdout (JSON-RPC 2.0). It opens no
network port. Every file it reads is untrusted input.
"""
