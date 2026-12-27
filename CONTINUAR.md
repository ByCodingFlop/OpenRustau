# Cómo continuar el proyecto

Guía para retomar OpenRustau en otro equipo. Lo siguiente es **la versión para
Linux (Arch)**. El mapa de piezas y archivos está en [MAPA.md](MAPA.md).

## Estado actual

- Versión 0.1.0, solo para Windows x64, basada en OpenUtau **0.1.576** (.NET 10).
- El programa compilado está en Releases; se genera con `build.ps1`,
  `app\build-app.ps1` e `install.ps1`, en ese orden.
- Son dos partes, y las dos hacen falta para la velocidad:
  1. **Motor** (`src/`): reemplaza `worldline.dll`, la biblioteca en C++.
  2. **Parche** (`app/openrustau.patch`): nombre, colores y logo, actualizador
     desactivado, y dos mejoras en `OpenUtau.Core/Render/Worldline.cs`: el tono de
     cada grabación se guarda en memoria y las notas se unen sin arreglos temporales.
- Pasaron las 10 pruebas del motor y 647 de OpenUtau (2 omitidas).

| 10 frases, 18,8 s de voz sin `.frq`, Intel N100 | Tiempo |
|---|---:|
| OpenUtau 0.1.576 | 22,0 s |
| Solo el motor en Rust | 12,5 s |
| Motor y parche | 4,5 s |

## Pasar a Linux

OpenUtau ya publica una versión para Linux x64, así que la interfaz y el audio
existen. Lo que falta está en este repositorio:

1. **`src/original.rs`**: es lo único del motor atado a Windows. Reenvía el tono
   (`F0`) y la salida de audio (`ou_*`) a la biblioteca original. Usa
   `LoadLibraryW`; en Linux tiene que usar `dladdr`, `dlopen` y `dlsym` para
   cargar `libworldline_original.so` desde la carpeta de `libworldline.so`. Cárgala
   sin `RTLD_GLOBAL`: las dos bibliotecas exportan los mismos nombres.
2. **`src/lib.rs`**: `mod original` está bajo `#[cfg(windows)]`. Sin ese módulo la
   biblioteca compila, pero le faltan funciones y el programa no arranca bien.
3. **`examples/compare.rs`**: también carga las bibliotecas con funciones de Windows.
4. **Scripts**: `build.ps1`, `app/build-app.ps1` e `install.ps1` necesitan su
   versión en `sh`. En Linux:
   - El motor sale en `target/release/libworldline.so`.
   - La original está en `runtimes/linux-x64/native/libworldline.so`, dentro del
     código de OpenUtau; se renombra a `libworldline_original.so`.
   - Se publica con `dotnet publish OpenUtau -c Release -r linux-x64
     --self-contained true`. Hazlo en Linux: `OpenUtau.Core.csproj` elige la
     biblioteca de ONNX según el sistema donde se compila.
   - `DirectML.dll` es solo de Windows. `prefs-default.json` sí hace falta.
   - Conviene una entrada `.desktop` con `branding/OpenRustau.png`.

En Arch hacen falta git, Rust, un enlazador (`base-devel`) y el SDK de .NET 10.

### Dónde guarda los datos

| | Windows | Linux |
|---|---|---|
| Voces, resamplers y preferencias | `Documentos\OpenUtau` | `~/.local/share/OpenUtau` |
| Caché | `Documentos\OpenUtau\Cache` | `~/.cache/OpenUtau` |

Las voces se copian tal cual, pero Linux distingue mayúsculas en los nombres de
archivo: si un `oto.ini` no coincide con su `.wav`, esa sílaba puede fallar.

## Cómo comprobar que está bien

1. `cargo test --release --lib`: 10 pruebas.
2. `compare` contra la biblioteca original: todas las filas deben decir "ok".
3. Abrir el programa, reproducir una canción con WORLDLINE-R y mirar que suene, que
   no haya errores en `Logs` y que no exista `openrustau.log` en la carpeta temporal.
4. Vaciar la caché antes de comparar tiempos con OpenUtau.

## Reglas que no hay que romper

- El sonido no cambia: el parche dio audio idéntico, bit a bit, al del motor solo.
- El resultado no depende del número de hilos: los bloques paralelos tienen tamaño
  fijo y los números aleatorios se toman por posición.
- Un fallo de Rust no puede salir por la interfaz de C: todo pasa por `run`.
- No bajar la prioridad de los hilos: con el equipo ocupado, el render se atasca.
- Mantener los créditos y las licencias. No copiar código de `tk::spline` (GPL) ni
  de libpyin, y no usar el logo oficial de Rust.

## Pendiente

- **Linux**, como se explica arriba.
- **Tono la primera vez**: sin `.frq` cuesta unos 270 ms por grabación nueva.
- **hifisampler**: no pasa por este motor. Es una red neuronal; con la gráfica del
  N100 (DirectML, solo en Windows) tarda 1,4 s por segundo de audio, y con el
  procesador entre 1,9 y 3,0. En Linux no hay DirectML, así que puede ir más lento.
  Divide los núcleos entre dos aunque el procesador no tenga Hyper-Threading: con
  2 notas a la vez, pasar de 1 a 2 hilos por nota lo bajó de 3,0 a 1,9.
- **Tensión** en notas por encima de unos 7350 Hz: no se aplica.
