---
title: Instalar
---

Un solo binario, compilado solo con `cargo`, con compilaciones estáticas para Linux, macOS y Windows. La última versión es {{% oxrokversion %}}, una versión preliminar, así que fija la versión.

## Desde crates.io

Con Rust 1.95 o más reciente:

```
cargo install oxrok --version {{% oxrokversion %}} --locked
```

Sin la versión, cargo instala la última versión estable, 0.2.0. O, desde un checkout, que incluye lo fusionado desde entonces:

```
cargo install --path . --locked
```

## Descargas de cada versión {#downloads}

La página de cada versión en GitHub tiene los archivos siguientes; la última es [{{% oxrokversion %}}](https://github.com/oxrok/oxrok/releases/tag/v{{% oxrokversion %}}). Las anteriores están en la [página de Releases](https://github.com/oxrok/oxrok/releases).

| archivo | qué es |
|---|---|
| `oxrok-<version>-x86_64-unknown-linux-musl.tar.gz` | línea de comandos, Linux x86_64 (estático) |
| `oxrok-<version>-aarch64-unknown-linux-musl.tar.gz` | línea de comandos, Linux aarch64 (estático) |
| `oxrok-<version>-x86_64-apple-darwin.tar.gz` | línea de comandos, macOS en Intel |
| `oxrok-<version>-aarch64-apple-darwin.tar.gz` | línea de comandos, macOS en Apple silicon |
| `oxrok-<version>-x86_64-pc-windows-msvc.zip` | línea de comandos, Windows x86_64 |
| `oxrok-<version>-vendored.tar.xz` | código fuente, con todas las crates incluidas |
| `Oxrok-UI-<version>-macos-arm64.dmg` | la interfaz, macOS en Apple silicon, firmada y notarizada |
| `Oxrok-UI-<version>-linux-x86_64.AppImage` | la interfaz, Linux x86_64, glibc 2.35 (Ubuntu 22.04) o posterior |
| `Oxrok-UI-<version>-windows-x86_64-setup.exe` | la interfaz, instalador para Windows x86_64 |

Un archivo de línea de comandos incluye `oxrok` compilado con `rustpython`, el directorio `decoders/` de libsigrokdecode 0.5.3 para tener junto a él, y las notas legales. El tarball de código fuente se compila con `make dist` sin red. Ninguno incluye firmware (ver [Firmware](#firmware)).

Cada archivo tiene un `.sha256` al lado, y `SHA256SUMS` lista los archivos de línea de comandos y el tarball de código fuente. Estos además tienen atestación, así que GitHub puede confirmar que los compiló el flujo de publicación a partir de la etiqueta:

```
sha256sum -c oxrok-{{% oxrokversion %}}-x86_64-unknown-linux-musl.tar.gz.sha256
gh attestation verify oxrok-{{% oxrokversion %}}-x86_64-unknown-linux-musl.tar.gz -R oxrok/oxrok \
  --signer-workflow oxrok/oxrok/.github/workflows/release.yml \
  --source-ref refs/tags/v{{% oxrokversion %}}
```

Los binarios de línea de comandos no están notarizados: si macOS se niega a ejecutar uno descargado con un navegador, `xattr -d com.apple.quarantine oxrok` quita la marca de descarga. El instalador de Windows no tiene firma de código, así que SmartScreen pregunta antes de ejecutarlo (Más información, luego Ejecutar de todas formas).

## Fedora, CentOS Stream y RHEL {#copr}

El [repositorio COPR](https://copr.fedorainfracloud.org/coprs/mangelajo/oxrok/) tiene dos paquetes:

- `oxrok`, la línea de comandos. Todos los decodificadores son nativos; los de Python, como los tuyos propios, se ejecutan en el CPython del sistema. Instala las [reglas de udev](#linux) para el usuario de la sesión, y trae `libsigrokdecode` y el firmware fx2lafw.
- `oxrok-ui`, la interfaz, que ejecuta los decodificadores de Python en su RustPython integrado.

```
sudo dnf copr enable mangelajo/oxrok
sudo dnf install oxrok oxrok-ui
```

Cubre Fedora 44, 45 y Rawhide, CentOS Stream 10 y RHEL 10 con EPEL, en x86_64 y aarch64. En CentOS Stream y RHEL, activa antes [EPEL](https://docs.fedoraproject.org/en-US/epel/); `dnf copr` viene de `dnf-plugins-core`. EPEL 10 no tiene `libsigrokdecode`, lo que no afecta a los decodificadores que trae oxrok, porque todos son nativos; solo importa para decodificadores de Python propios (ver [Características](#features)).

El repositorio se compila desde cada commit de `main`, no solo desde las versiones publicadas, así que puede ir por delante de la última: `.main.<n>.g<commit>` al final del release del paquete indica `<n>` commits después de la versión que nombra.

## En Linux {#linux}

Un dispositivo USB es solo de root sin una regla de udev, y oxrok incluye esas reglas. `oxrok --udev-rules` imprime las reglas para los dispositivos USB y HID que abren los drivers, generadas desde los ids de los propios drivers; `contrib/60-oxrok.rules` es esa salida. Por sí solas no conceden nada: etiquetan el dispositivo con `ID_OXROK=1`, así que instala ese archivo junto con uno de `contrib/61-oxrok-uaccess.rules` (el usuario conectado, mediante logind) o `contrib/61-oxrok-plugdev.rules` (grupo `plugdev`) en `/etc/udev/rules.d/`. Los puertos serie detrás de un cable USB no están ahí: los cubre el grupo del tty, `dialout` o `uucp`. macOS y Windows no necesitan nada más allá de las [notas USB]({{< relref "docs/usb" >}}).

Los [paquetes de COPR](#copr) instalan estas reglas por ti.

## Firmware {#firmware}

Los drivers que cargan firmware lo buscan donde lo hace libsigrok (`SIGROK_FIRMWARE_DIR`, `sigrok-firmware` en los directorios de datos), probando primero los nombres de oxrok en cada paso, y en el directorio de firmware del usuario (`~/.local/share/oxrok-firmware` por defecto, o `OXROK_FIRMWARE_INSTALL_DIR`). No se incluye firmware, pero oxrok lo obtiene:

```
oxrok firmware list     # qué carga cada driver y si está instalado
oxrok firmware fetch    # descargar, extraer e instalar: paquetes, archivos o ids de driver
oxrok firmware import   # desde instaladores, archivos o carpetas que ya tengas
oxrok firmware info     # de dónde viene uno
```

`fetch` necesita la feature `firmware-download`, que la feature `cli` por defecto ya incluye, así que el paquete de crates.io y los archivos de las versiones la tienen.

## Características {#features}

| característica | qué hace | necesita |
|---|---|---|
| `cli` (por defecto) | el binario `oxrok` | |
| `nusb` (por defecto) | backend USB puro en Rust: Linux, macOS, Windows, Android | |
| `libusb` | backend libusb, también para BSD, Solaris, Haiku; compilado desde el código fuente. `OXROK_USB_BACKEND=libusb` lo selecciona; nusb sigue siendo el predeterminado | un compilador de C |
| `rustpython` | decodificadores Python sobre RustPython, integrados en el binario | Rust 1.96 o más reciente, `--locked` |
| `python` | decodificadores Python sobre el CPython del sistema, mediante pyo3 | Python 3.9 o más reciente con su biblioteca compartida, en compilación y ejecución |

```
cargo install --path . --locked --features rustpython
cargo install --path . --locked --features python
```

Cualquiera de las dos características necesita los decodificadores: `brew install libsigrokdecode`, el paquete de tu distribución, o el directorio `decoders` de un checkout de libsigrokdecode (0.5.3 es la versión que sigue oxrok). Para comprobarlo:

```
oxrok -L                       # también lista los decodificadores Python
oxrok -P can --show            # un decodificador sin versión nativa
```

Un decodificador nativo tiene prioridad sobre uno Python con el mismo id. Con ambas características, se usa CPython salvo que se defina `OXROK_PYTHON=rustpython`.
