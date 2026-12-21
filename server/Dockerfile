# tusd v2.10.4 rebuilt with a patched Go toolchain and golang.org/x/net: the upstream
# binary is built with go1.27.4 and x/net v0.62.0. Drop this stage once a tusd release
# ships with go >= 1.27.5 and x/net >= 0.64.0.
FROM golang:1.27.5-alpine AS tusd
ARG TUSD_VERSION=v2.10.4
RUN apk add --no-cache git
RUN git clone --depth 1 --branch ${TUSD_VERSION} https://github.com/tus/tusd /src
WORKDIR /src
RUN go get golang.org/x/net@v0.64.0 && go mod tidy
RUN CGO_ENABLED=0 go build \
      -ldflags="-X github.com/tus/tusd/v2/cmd/tusd/cli.VersionName=${TUSD_VERSION}" \
      -o /tusd ./cmd/tusd/main.go

# tusd with Turnstile's hooks. The base image already ships bash and jq, which the hooks use.
FROM tusproject/tusd:v2.10.4

# Uranus builds without --pull, so upgrade the Alpine packages here rather than trust the cached base.
# Bump the date to pull newer package fixes; otherwise Docker reuses the cached layer.
USER root
RUN echo "packages as of 2026-12-21" && apk upgrade --no-cache
COPY --from=tusd /tusd /usr/local/bin/tusd
USER tusd

COPY --chmod=0755 hooks/ /srv/tusd-hooks/
