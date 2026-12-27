# OpenRustau

Motor de render en Rust para [OpenUtau](https://github.com/openutau/OpenUtau).
Sustituye a `worldline.dll`, la biblioteca en C++ que usan los renderizadores
WORLDLINE-R y Worldline-R1.1, con la misma interfaz y el mismo sonido.

*A Rust render engine for OpenUtau: a drop-in `worldline.dll` with the same
interface and the same sound. English summary [below](#english).*

OpenRustau no es OpenUtau ni una versión oficial suya. El programa, la interfaz
y los phonemizers siguen siendo los de OpenUtau; aquí solo cambia el motor.

## Resultados

Medido en un portátil con Intel N100 (4 núcleos), contra la DLL de OpenUtau
0.1.576 y con una grabación de 4 s. Tiempos en ms, mediana de 3:

| | Original | OpenRustau | Mejora |
|---|---:|---:|---:|
| Análisis (WORLDLINE-R) | 488 | 45 | 10,8× |
| Síntesis (WORLDLINE-R) | 220 | 38 | 5,8× |
| Análisis (R1.1) | 198 | 30 | 6,6× |
| Síntesis (R1.1) | 350 | 76 | 4,6× |

OpenUtau ya reparte las notas entre varios hilos, así que dentro del programa la
ganancia del motor es menor. Tiempo por nota de análisis más síntesis, según los
hilos de render configurados:

| Hilos en OpenUtau | Original | OpenRustau | Mejora |
|---|---:|---:|---:|
| 1 | 1004 | 141 | 7,1× |
| 2 (por defecto) | 441 | 108 | 4,1× |
| 4 | 384 | 197 | 1,9× |

Son medidas del motor, no del programa completo, y varían entre ejecuciones: con
4 hilos, otra prueba dio 2,8×.

La diferencia con el audio original es inaudible. En esa grabación queda más de
200 dB por debajo de la señal; en 104 renders de 13 voces, entre 82 y 280 dB. Los
valores bajos aparecen en grabaciones largas. Excepción: la tensión no se aplica
a notas por encima de unos 7350 Hz.

## Por qué es más rápido

- Los fotogramas y los pulsos se calculan en paralelo, en todos los núcleos.
- `exp`, `log`, `sin` y `cos` están vectorizados. Se usa AVX2/FMA si el
  procesador lo tiene, y se detecta al arrancar.
- Se eliminan cálculos cuyo resultado se descartaba, como la pasada "love
  train" de D4C, que con el umbral de OpenUtau nunca influye.
- Las transformadas de fase mínima aprovechan que sus datos son reales.

El resultado no depende del número de hilos. `OPENRUSTAU_THREADS` limita cuántos
son. Si algún cálculo falla, esa parte queda en silencio y el motivo se anota en
`%TEMP%\openrustau.log`.

## Instalación (Windows x64)

Lo más fácil es descargar `OpenRustau-win-x64.zip` desde
[Releases](https://github.com/ByCodingFlop/OpenRustau/releases), descomprimirlo y
abrir `OpenRustau.exe`. No puede estar abierto a la vez que OpenUtau.

### Compilar solo el motor

Hace falta tener OpenUtau instalado. El script crea una copia aparte, con su
acceso directo "OpenRustau", y no modifica la instalación original. La copia
comparte con ella las voces, las preferencias y la caché: después de cambiar de
motor, vacía la caché desde el programa para volver a renderizar.

```powershell
powershell -ExecutionPolicy Bypass -File build.ps1
powershell -ExecutionPolicy Bypass -File install.ps1
```

Para desinstalarla, borra `%LOCALAPPDATA%\Programs\OpenRustau` y el acceso
directo del menú Inicio.

### Con el nombre y el logo de OpenRustau

Compila el programa desde el código de OpenUtau 0.1.576, con otro nombre, logo y
colores, y sin el actualizador automático, que instalaría el programa oficial.
Necesita git y el SDK de .NET 10.

Esta versión también acelera la parte de WORLDLINE-R escrita en C#: une las notas
sin arreglos temporales y recuerda el tono de cada grabación, que OpenUtau vuelve
a calcular en cada nota si la voz no trae archivos `.frq`. Con 10 frases y una voz
así, 18,8 s de audio tardaron 22,0 s en OpenUtau, 12,5 s solo con el motor y 4,5 s
con esta versión. El sonido es idéntico, bit a bit, al del motor solo.


```powershell
powershell -ExecutionPolicy Bypass -File app\build-app.ps1
powershell -ExecutionPolicy Bypass -File install.ps1 -OpenUtau app\out
```

Si OpenUtau se actualiza, borra la copia y vuelve a crearla. Esta versión sigue
la interfaz de `worldline` de OpenUtau 0.1.576.

## Qué no cambia

La salida de audio y la detección de tono (pYIN, DIO, Harvest) siguen en la
biblioteca original, que la copia conserva como `worldline_original.dll`. Este
repositorio no la incluye. Tampoco se aceleran los renderizadores que no usan
worldline: DiffSinger, ENUNU, VOICEVOX o los resamplers externos.

## Comprobar el resultado

```powershell
cargo test --release
cargo run --release --example compare -- ORIGINAL.dll target\release\worldline.dll voz.wav
```

`compare` ejecuta las dos bibliotecas con la misma entrada y mide la diferencia
y el tiempo de cada una.

## Créditos

- **[OpenUtau](https://github.com/openutau/OpenUtau)**, de StAkira y sus
  colaboradores (MIT). OpenRustau es una adaptación a Rust de su biblioteca
  `worldline`: la interfaz, los efectos y el ruido continuo de R1.1 son suyos.
- **[WORLD](https://github.com/mmorise/World)**, de Masanori Morise
  (BSD de 3 cláusulas). Los algoritmos CheapTrick, D4C y la síntesis están
  adaptados de su código.
- **[RustFFT](https://github.com/ejmahler/RustFFT)**,
  **[RealFFT](https://github.com/HEnquist/realfft)** y
  **[Rayon](https://github.com/rayon-rs/rayon)**.
- **[Zword](https://github.com/sai2fast/zword)** (Apache-2.0), usado para
  revisar la biblioteca original compilada. No contiene código suyo.

## Licencia

El código nuevo es [MIT](LICENSE). Las partes adaptadas conservan sus licencias:
[OpenUtau](licenses/OpenUtau.txt) y [WORLD](licenses/WORLD.txt). Las de las
bibliotecas de Rust están en [RUST-CRATES](licenses/RUST-CRATES.txt).

## English

OpenRustau is an unofficial, drop-in Rust replacement for `worldline.dll`, the
C++ library behind OpenUtau's WORLDLINE-R and Worldline-R1.1 renderers. It
renders frames and pulses in parallel, vectorizes the math (AVX2/FMA when
available) and skips work whose result was discarded. `install.ps1` makes a
separate copy of an installed OpenUtau and leaves the original untouched. Audio
output and pitch detection still go to the original library, which is not
included here. Based on OpenUtau (MIT, StAkira) and WORLD (BSD-3-Clause,
M. Morise).
