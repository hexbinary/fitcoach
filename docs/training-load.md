# Training load without Strava

Research of 2026-12-14. Replaces Strava's `suffer_score` (Relative Effort) as the input to weekly load and the fitness model (ATL/CTL/TSB).

Goal: a published, documented formula computed from our own HR samples, treating Garmin and Peloton the same way. It is not tuned to Strava's or Garmin's numbers (see [strava-terms.md](strava-terms.md) for why not Strava).

## Candidate formulas

All take HR samples and time. Let x = (HR − HR_rest) / (HR_max − HR_rest), clamped to [0, 1].

| Formula | Definition | Notes |
|---|---|---|
| **Banister TRIMP** (1991) | Σ minutes × x × 0.64·e^(k·x); k = 1.92 male, 1.67 female | The standard base. Runalyze builds ATL/CTL on it; GoldenCheetah's TRIMP Points are Banister with Green et al.'s coefficient |
| **TRIMP(100) / HRSS** | Banister × 100 / (60 × x_T × 0.64·e^(k·x_T)), where x_T is x at lactate threshold HR | One hour at threshold = 100. A constant multiple of Banister for fixed inputs: changes units, not ranking. GoldenCheetah: TRIMP(100); intervals.icu: HRSS |
| **Edwards** (1993) | Σ minutes in %HR_max zones (50–60, 60–70, 70–80, 80–90, 90–100) × 1–5 | Simple; step changes at zone edges |
| **Three-zone (Lucia)** | Σ minutes in 3 zones anchored to ventilatory thresholds × 1/2/3 | Needs measured thresholds |

Sources disagree on details:
- GoldenCheetah keeps 0.64 for both sexes and changes only the exponent. Some write-ups pair 0.86 with 1.67 for women; in the TRIMP(100) ratio the prefactor cancels.
- GoldenCheetah computes from **one average HR per activity**; intervals.icu reconstructions sum **per sample**. These differ because the exponential is nonlinear (see finding 1).
- intervals.icu does not publish its exact HRSS formula. Its staff describe the scale as "100 = 1h max effort". GoldenCheetah's code is GPL: cite the papers in our spec, not that code.

### Worked example (unit test)
From Better Workouts: max 200, resting 40, 30 min at 130 bpm. x = 90/160 = 0.5625, giving 30 × 0.5625 × 0.64·e^(1.92 × 0.5625) = **31.80** (published as 32). Our implementation reproduces it.

A second online example (KS Endurance, 45 min at 160 bpm, resting 40, max 190, "118 TRIMP") does not reproduce from its own intermediate values. Do not use it as a test.

## Checks against real data

Run on one athlete's Garmin runs and Peloton rides, with no Strava data. The scripts and numbers are kept privately; these are the general findings. One athlete is enough to catch mistakes, not to prove a formula.

**The heart-rate formulas agree with each other.** Banister, Edwards and three-zone load ranked sessions almost identically, and close to Garmin's own training load (Spearman about 0.93; plain minutes 0.87). They differ mainly in scale. Since no coaching rule reads an absolute load value, the choice among them is low-risk.

**Garmin's training load is not a reference.** It is an EPOC-based (Firstbeat) measure. It scored easy runs and very long efforts far lower than Banister did, so it can understate long aerobic volume. Use it as a sanity check only.

### Finding 1: compute per sample, not from average HR
The exponential is nonlinear, so average HR undercounts: typically by about 5%, and by up to a third on uneven efforts such as mountain days and intervals. Garmin details and Peloton graphs both provide samples.

### Finding 2: max HR is the most sensitive input
A device's max HR setting can be far from the athlete's real one, and an error of about 20 bpm changed load by roughly a third. Every anchor comes from the athlete's dated thresholds, never from device settings.

### Finding 3: daily resting HR can't be used raw
Garmin's daily values include implausible spikes. A high resting value shrinks the HR reserve and undercounts that day's load. Fix: **28-day trailing median of plausible values**. The 35–80 bpm range used here is a starting point, and needs checking for other athletes.

### Finding 4: device lactate thresholds may be untested defaults
Treat them as unconfirmed until there is a test. TRIMP(100) needs a provisional threshold HR until then, and the choice only rescales. For an example athlete with max HR 190:

| Threshold HR | Rest 50 | Rest 55 |
|---|---|---|
| 155 | × 0.823 | × 0.848 |
| 160 | × 0.733 | × 0.752 |
| 165 | × 0.655 | × 0.669 |

Changing the threshold later is a one-time rescale of history, recorded as a new derivation version.

## Proposed spec
1. **Per-sample Banister TRIMP**, with the coefficients for the athlete's sex (exponent 1.92 male, 1.67 female), time between samples clamped to 1–30 s (as v1 does).
2. **Inputs:**
   - HR_max and threshold HR from the canonical store, each dated;
   - HR_rest as the 28-day trailing median of plausible daily values (35–80).
3. **Stored as TRIMP(100):** 100 = one hour at threshold HR. The derivation version records the anchors used.
4. **Fitness model:** ATL and CTL as exponential averages over 7 and 42 days; TSB = CTL − ATL.
5. **Activities without HR** (some strength sessions, old manual entries): load is null, never zero; weekly load reports how many activities had no HR.
6. **Tests:**
   - the published worked example;
   - the resting-HR spike and clamp cases;
   - one Garmin run and one Peloton ride from synthetic or scrubbed fixtures;
   - average-HR vs per-sample on a synthetic interval session.

## Open items
- **Effort-based load** (session RPE × minutes) runs alongside this and covers sessions without HR. The two are never added together. See [plan.md](plan.md).
- **Provisional threshold HR** before a lactate test: how the app should suggest one.
- **Validate against performance, not vendors.** Check whether load predicts the athlete's own markers, such as power or pace at a fixed heart rate.

## Sources
- Better Workouts, [What is Training Load?](https://betterworkouts.helpscoutdocs.com/article/12-what-is-training-load) (worked example)
- KS Endurance Training, [Training load: an individualized approach](https://ksendurancetrainingenglish.substack.com/p/training-load-an-individualized-approach) (example with arithmetic error)
- Runalyze, [Glossary: ATL](https://runalyze.com/glossary/atl), [Understanding the calculations](https://blog.runalyze.com/tutorial/runalyze-understanding-the-calculations/)
- intervals.icu forum: [HRSS (normalized TRIMP)](https://forum.intervals.icu/t/hrss-normalized-trimp-training-load/569), [Is the formula for load from HR public domain?](https://forum.intervals.icu/t/is-the-formula-for-load-from-hr-public-domain/118072), [How training load estimation from HR works](https://forum.intervals.icu/t/how-training-load-estimation-from-hr-works/280)
- GoldenCheetah, [TRIMPPoints.cpp](https://raw.githubusercontent.com/GoldenCheetah/GoldenCheetah/master/src/Metrics/TRIMPPoints.cpp) (GPL; read for the method only)
- Polar, [Training Load Pro white paper](https://www.polar.com/img/static/whitepapers/pdf/polar-training-load-pro-white-paper.pdf)
- Firstbeat, [Training Load sports guide](https://content.firstbeat.com/hubfs/Sports/Sports%20Guides/Sports%20Guides%20(English)/ENG-Sports-Guide-Training%20Load.pdf)
