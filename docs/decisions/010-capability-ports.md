# 010. Capabilities as versioned ports with provider adapters

- **Status:** accepted
- **Date:** 2026-11-26

## Context

Video, messaging, payments, files, calendar, signature, evidence, claims, documents, search and sync providers differ per agency and change over time.

## Decision

Each capability is a versioned trait in `kernel-api`. Providers are adapters (Rust crate or WASM). Tenants bind a provider in config with vault references for secrets. Provider webhooks are normalized into platform events. Every adapter passes a shared conformance suite.

**Added 26 Nov 2026 (feature audit):** new ports **Extraction** (OCR of uploaded documents), **Assist** (AI drafting,
transcription), **CRM sync** and **Learning platform** (launch external training, receive completion). Their output
is always a suggestion written to a draft for a person to confirm, never a validation. Every adapter of a port that
sends messages has a sandbox mode (ADR 023).

## Alternatives considered

- Calling provider SDKs from modules: lock-in and divergent behaviour.

## Consequences

- Lowest-common-denominator risk: ports allow optional extensions declared by the adapter.

## How it is enforced or revisited

Conformance suite per port in CI; lint forbids provider SDK imports outside adapters.
