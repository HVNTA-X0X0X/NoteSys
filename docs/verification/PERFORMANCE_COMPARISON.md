# NoteSys v0.41 headless release stress tests

CPU-side egui and synthetic inputs. Windows GPU, stylus, and platform idle gates require hardware measurements.

## ST-1 Idle burn

74 scheduled CPU-side frames in 30 seconds, 0.02% process CPU normalized across 16 logical CPUs

## ST-2 Heavy ink canvas

10,000 strokes (745322 samples), 50 text boxes, 0.5–3× zoom and pan. CPU UI + tessellation              n=1021  p50=   1.03  p95=   1.58  p99=   1.97  max=    3.66 ms   >8.3ms: 0    >16.7ms: 0   . 0.63% process CPU normalized across 16 logical CPUs. Native GPU/scan-out and edit-mode reflow pending.

## ST-3 Concurrent 300-page PDF import

Opened 300/300 pages in 4.42s. Input handler                      n=321   p50=   0.00  p95=   0.01  p99=   0.11  max=    0.18 ms   >8.3ms: 0    >16.7ms: 0   . 3.20% process CPU normalized across 16 logical CPUs. Synthetic pointer input handler only. Native stylus latency and confirmed simultaneous Knowledge text editing pending.

## ST-4 Knowledge 5,000 blocks

5,000 mixed blocks + three 1,000-row inline databases. CPU UI + tessellation              n=240   p50=   0.16  p95=   1.08  p99=   1.76  max=    7.52 ms   >8.3ms: 0    >16.7ms: 0   . Full slash/filter interaction and heap allocation limit pending.

## ST-5 Knowledge 2,000-note graph

2000 indexed notes and 8000 edges. CPU UI + tessellation              n=240   p50=   9.15  p95=   9.93  p99=  10.39  max=   10.91 ms   >8.3ms: 167  >16.7ms: 0   . First unscheduled frame: Some(2.8833334) s simulated. Drag/slider automation and native CPU after freeze pending.

## ST-6 Motion component burst

Kokonut smooth_tab, dynamic_text, ai_text_loading, page_flip, morph dock, split-flap, 1,000-grain curl-noise dissolve & ai-voice waveform. CPU UI + tessellation              n=145   p50=   0.46  p95=   0.75  p99=   0.95  max=    1.25 ms   >8.3ms: 0    >16.7ms: 0   . 0.39% process CPU normalized across 16 logical CPUs. First idle schedule after waveform stops: None ms.

## ST-7 Memory soak

10 seconds, 50 archive open/close cycles, 20 route changes and 20 PDF imports/removals. RSS (MiB) baseline Some(454.28515625), sampled peak Some(454.28515625), final Some(5.24609375), delta Some(-449.0390625).
