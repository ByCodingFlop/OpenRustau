# Mapa de OpenRustau

## Cómo encajan las piezas

```mermaid
flowchart TD
    UI["Programa: ventanas, botones y ajustes<br/>(OpenUtau, C#)"]
    UI --> R{"Renderizador de la pista"}
    R -->|WORLDLINE-R / R1.1| W["worldline.dll<br/>motor OpenRustau, Rust"]
    R -->|CLASSIC| X["Programa externo<br/>hifisampler, TIPS..."]
    R -->|DiffSinger, ENUNU...| D["Modelos de IA"]
    W --> A["Análisis de la voz<br/>src/analysis.rs"]
    W --> S["Síntesis<br/>src/synthesis.rs"]
    W -->|tono y salida de audio| O["worldline_original.dll<br/>C++ de OpenUtau"]
    style W fill:#F74C00,color:#fff
    style A fill:#FF9A5C,color:#000
    style S fill:#FF9A5C,color:#000
```

Solo se acelera lo que está en naranja. **Una pista con hifisampler no pasa por
este motor.**

## Archivos

| Archivo | Qué hace |
|---|---|
| `src/lib.rs` | Funciones que llama OpenUtau (interfaz de C) y pruebas |
| `src/analysis.rs` | CheapTrick y D4C: espectro y aire de la voz |
| `src/synthesis.rs` | Convierte el análisis en audio, pulso a pulso |
| `src/continuous.rs` | Ruido continuo de Worldline-R1.1 |
| `src/effects.rs` | Género y tensión |
| `src/codec.rs` | Decodifica espectros comprimidos |
| `src/simd.rs` | Matemática vectorizada, con AVX2/FMA si existe |
| `src/fft.rs`, `src/rng.rs` | Transformadas y números aleatorios |
| `src/pool.rs` | Hilos de trabajo |
| `src/original.rs` | Llamadas que se pasan a la DLL original |
| `examples/compare.rs` | Compara sonido y tiempo con la DLL original |
| `build.ps1` | Prueba y compila el motor sin dejar rutas privadas dentro |
| `app/` | Parche y script para compilar el programa con nombre y logo propios |
| `install.ps1` | Crea la copia OpenRustau sin tocar OpenUtau |
| `branding/` | Logo, letras y el script que los dibuja |
| `licenses/` | Licencias de OpenUtau y WORLD |

## Qué se ha hecho

1. Se leyó el código de OpenUtau. Es abierto, así que no hizo falta
   descompilarlo; zword sirvió para revisar la DLL ya compilada.
2. Se midió el motor original: casi todo el tiempo está en análisis y síntesis.
3. Se reescribieron esas partes en Rust, en paralelo y vectorizadas.
4. Se comparó el audio con el original: la diferencia es inaudible.
5. Se creó un instalador que hace una copia aparte.
6. Se revisaron por separado el sonido, el código y la interfaz.
7. Se diseñó una identidad propia: logo, nombre y color naranja.

## Lo que se aprendió

- **La copia usa la misma carpeta de datos** que OpenUtau: voces, preferencias y
  caché. Para comparar los dos motores hay que vaciar antes la caché.
- **El actualizador de OpenUtau** instalaría el programa oficial, no OpenRustau.
- **El motor no era el único freno.** Sin archivos `.frq`, OpenUtau calcula el tono
  de la grabación entera (unos 270 ms) en cada nota. El parche de `app/` lo guarda
  en memoria y une las notas en `Worldline.cs` sin arreglos temporales.
- **No bajar la prioridad de los hilos.** OpenUtau espera su resultado, así que
  con el equipo ocupado el render se atascaba.
- **hifisampler calcula mal los núcleos** en procesadores sin Hyper-Threading,
  como el Intel N100, pero con la gráfica integrada (su opción automática) no
  influye: tardó 1,4 s por segundo de audio, frente a 1,9 s o más sin ella.

## Pendiente

- Buscar cómo acelerar hifisampler.
- Versión para Linux: `src/original.rs` solo carga la biblioteca original en Windows.
- Acelerar el cálculo del tono la primera vez que se usa cada grabación.
