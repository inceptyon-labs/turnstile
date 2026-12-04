# tusd with Turnstile's hooks. The base image already ships bash and jq, which the hooks use.
FROM tusproject/tusd:v2.10.4

COPY --chmod=0755 hooks/ /srv/tusd-hooks/
