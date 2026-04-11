FROM gcr.io/distroless/static:nonroot
COPY dist/setup-deno /usr/local/bin/setup-deno
COPY provider/provider.yaml /artifact/provider.yaml
COPY packaging/artifact-metadata.yaml /artifact/metadata.yaml
ENTRYPOINT ["/usr/local/bin/setup-deno"]
