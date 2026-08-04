# Vendored `sui-indexer-alt-framework`

Copied from MystenLabs/sui `mainnet` (`1f6e1e6`) with a small patch:

- `StreamingClientArgs.streaming_auth_bearer` (`STREAMING_AUTH_BEARER` / `--streaming-auth-bearer`)
- `GrpcStreamingClient` attaches `Authorization: Bearer …` via `sui_rpc::client::HeadersInterceptor`

Use with Alchemy:

```bash
export STREAMING_AUTH_BEARER=alch_...
./target/release/simple-sui-indexer \
  --remote-store-url https://checkpoints.mainnet.sui.io \
  --streaming-url https://sui-mainnet.g.alchemy.com:443
```

Do **not** put the API key in the URL path (`/v2/<key>` is JSON-RPC only).
