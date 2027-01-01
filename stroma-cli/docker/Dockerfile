# syntax=docker/dockerfile:1
# Lo escribió `stroma add docker`, y es tuyo: cámbialo. Construye con `instalacion/construir.sh`, que deja las bibliotecas en `vendor/`.
# Aquí se compila sin red y sin llaves de GitHub.
#islas#
FROM --platform=$BUILDPLATFORM node:24-bookworm-slim AS islas
WORKDIR /islas
COPY islas/package.json islas/package-lock.json ./
RUN npm ci
COPY islas/ ./
RUN npm run build
#fin#

# Compila con el procesador de esta computadora para el del servidor: imitarlo tarda varias veces más.
FROM --platform=$BUILDPLATFORM rust:1-bookworm AS programa
WORKDIR /obra
ARG BUILDARCH TARGETARCH
RUN case "$TARGETARCH" in \
        amd64) destino=x86_64-unknown-linux-gnu compilador=gcc-x86-64-linux-gnu libc=libc6-dev-amd64-cross ;; \
        arm64) destino=aarch64-unknown-linux-gnu compilador=gcc-aarch64-linux-gnu libc=libc6-dev-arm64-cross ;; \
        *) echo "Sin compilador para $TARGETARCH" >&2; exit 1 ;; \
    esac \
    && echo "$destino" > /destino \
    && if [ "$BUILDARCH" != "$TARGETARCH" ]; then \
        apt-get update && apt-get install -y --no-install-recommends "$compilador" "$libc" && rustup target add "$destino"; \
    fi
ENV CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc
COPY . .
RUN mkdir -p .cargo && cp vendor/config.toml .cargo/config.toml
RUN --mount=type=cache,target=/obra/target \
    cargo build --release --offline --locked --target "$(cat /destino)" && cp "target/$(cat /destino)/release/__NOMBRE__" /programa
# Las migraciones que se juntaron, para una base que va a medias.
RUN mkdir /junto && if [ -d migraciones ]; then cp -r migraciones /junto/; fi

FROM debian:bookworm-slim
#video#
RUN apt-get update && apt-get install -y --no-install-recommends ffmpeg && rm -rf /var/lib/apt/lists/*
#fin#
# Corre sin permisos de administrador.
RUN useradd --system --uid 10001 programa && mkdir /archivos && chown programa /archivos
# Para comprobar el https de otros servicios.
COPY --from=programa /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/
COPY --from=programa /programa /usr/local/bin/__NOMBRE__
COPY --from=programa /junto/ /
#islas#
COPY --from=islas /islas/dist /islas
ENV ISLAS=/islas
#fin#
USER programa
ENV ESCUCHA=0.0.0.0:8080
EXPOSE 8080
ENTRYPOINT ["__NOMBRE__"]
CMD ["serve"]
