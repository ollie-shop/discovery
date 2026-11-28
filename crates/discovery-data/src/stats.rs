//! Statistics for discovery: proportions, lifts, sample sizes, multiple testing and the
//! funnel log split. Pure functions, no dependencies.

use serde::{Deserialize, Serialize};

const SQRT_2PI: f64 = 2.506_628_274_631_000_5;

/// Standard normal CDF (Hart 1968 / West 2005, ~1e-14 absolute accuracy).
pub fn normal_cdf(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    let xa = x.abs();
    let c = if xa > 37.0 {
        0.0
    } else {
        let e = (-xa * xa / 2.0).exp();
        if xa < 7.071_067_811_865_47 {
            let mut b = 3.526_249_659_989_11e-2 * xa + 0.700_383_064_443_688;
            b = b * xa + 6.373_962_203_531_65;
            b = b * xa + 33.912_866_078_383;
            b = b * xa + 112.079_291_497_871;
            b = b * xa + 221.213_596_169_931;
            b = b * xa + 220.206_867_912_376;
            let num = e * b;
            let mut d = 8.838_834_764_831_84e-2 * xa + 1.755_667_163_182_64;
            d = d * xa + 16.064_177_579_207;
            d = d * xa + 86.780_732_202_946_1;
            d = d * xa + 296.564_248_779_674;
            d = d * xa + 637.333_633_378_831;
            d = d * xa + 793.826_512_519_948;
            d = d * xa + 440.413_735_824_752;
            num / d
        } else {
            let mut b = xa + 0.65;
            b = xa + 4.0 / b;
            b = xa + 3.0 / b;
            b = xa + 2.0 / b;
            b = xa + 1.0 / b;
            e / b / SQRT_2PI
        }
    };
    if x > 0.0 { 1.0 - c } else { c }
}

/// Inverse standard normal CDF (Acklam + one Halley refinement step).
pub fn normal_inv_cdf(p: f64) -> f64 {
    if p <= 0.0 {
        return f64::NEG_INFINITY;
    }
    if p >= 1.0 {
        return f64::INFINITY;
    }
    const A: [f64; 6] = [
        -3.969_683_028_665_376e1,
        2.209_460_984_245_205e2,
        -2.759_285_104_469_687e2,
        1.383_577_518_672_69e2,
        -3.066_479_806_614_716e1,
        2.506_628_277_459_239,
    ];
    const B: [f64; 5] = [
        -5.447_609_879_822_406e1,
        1.615_858_368_580_409e2,
        -1.556_989_798_598_866e2,
        6.680_131_188_771_972e1,
        -1.328_068_155_288_572e1,
    ];
    const C: [f64; 6] = [
        -7.784_894_002_430_293e-3,
        -3.223_964_580_411_365e-1,
        -2.400_758_277_161_838,
        -2.549_732_539_343_734,
        4.374_664_141_464_968,
        2.938_163_982_698_783,
    ];
    const D: [f64; 4] = [
        7.784_695_709_041_462e-3,
        3.224_671_290_700_398e-1,
        2.445_134_137_142_996,
        3.754_408_661_907_416,
    ];
    const P_LOW: f64 = 0.02425;
    let tail = |q: f64| {
        (((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    };
    let mut x = if p < P_LOW {
        tail((-2.0 * p.ln()).sqrt())
    } else if p <= 1.0 - P_LOW {
        let q = p - 0.5;
        let r = q * q;
        (((((A[0] * r + A[1]) * r + A[2]) * r + A[3]) * r + A[4]) * r + A[5]) * q
            / (((((B[0] * r + B[1]) * r + B[2]) * r + B[3]) * r + B[4]) * r + 1.0)
    } else {
        -tail((-2.0 * (1.0 - p).ln()).sqrt())
    };
    let e = normal_cdf(x) - p;
    let u = e * SQRT_2PI * (x * x / 2.0).exp();
    x -= u / (1.0 + x * u / 2.0);
    x
}

/// Two-sided p-value of a z statistic.
pub fn p_two_sided(z: f64) -> f64 {
    2.0 * (1.0 - normal_cdf(z.abs()))
}

/// Pooled two-proportion z test result.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TwoProportion {
    pub rate_a: f64,
    pub rate_b: f64,
    /// rate_a − rate_b (absolute, 0..1).
    pub diff: f64,
    pub z: f64,
    /// Two-sided p-value.
    pub p: f64,
}

/// Pooled two-proportion z test of `xa/na` against `xb/nb`.
pub fn two_proportion_z(xa: u64, na: u64, xb: u64, nb: u64) -> TwoProportion {
    let (na_f, nb_f) = (na as f64, nb as f64);
    let ra = if na > 0 { xa as f64 / na_f } else { 0.0 };
    let rb = if nb > 0 { xb as f64 / nb_f } else { 0.0 };
    let z = if na > 0 && nb > 0 {
        let pool = (xa + xb) as f64 / (na_f + nb_f);
        let se = if pool > 0.0 && pool < 1.0 {
            (pool * (1.0 - pool) * (1.0 / na_f + 1.0 / nb_f)).sqrt()
        } else {
            0.0
        };
        if se > 0.0 { (ra - rb) / se } else { 0.0 }
    } else {
        0.0
    };
    TwoProportion {
        rate_a: ra,
        rate_b: rb,
        diff: ra - rb,
        z,
        p: p_two_sided(z),
    }
}

/// Wilson score interval for `x/n` at confidence `1 - alpha`.
pub fn wilson_ci(x: u64, n: u64, alpha: f64) -> (f64, f64) {
    if n == 0 {
        return (0.0, 1.0);
    }
    let z = normal_inv_cdf(1.0 - alpha / 2.0);
    let n_f = n as f64;
    let p = x as f64 / n_f;
    let z2 = z * z;
    let denom = 1.0 + z2 / n_f;
    let center = (p + z2 / (2.0 * n_f)) / denom;
    let half = z * (p * (1.0 - p) / n_f + z2 / (4.0 * n_f * n_f)).sqrt() / denom;
    ((center - half).max(0.0), (center + half).min(1.0))
}

/// Ratio of two rates with a log-normal CI.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RatioCi {
    /// rate_a / rate_b (None when rate_b = 0).
    pub ratio: Option<f64>,
    /// Lift = ratio − 1.
    pub lift: Option<f64>,
    pub low: Option<f64>,
    pub high: Option<f64>,
}

/// Lift of `xa/na` over `xb/nb` with a log-normal (Katz) CI on the ratio.
pub fn ratio_ci(xa: u64, na: u64, xb: u64, nb: u64, alpha: f64) -> RatioCi {
    if na == 0 || nb == 0 || xb == 0 {
        return RatioCi {
            ratio: None,
            lift: None,
            low: None,
            high: None,
        };
    }
    let ra = xa as f64 / na as f64;
    let rb = xb as f64 / nb as f64;
    let ratio = ra / rb;
    if xa == 0 {
        return RatioCi {
            ratio: Some(ratio),
            lift: Some(ratio - 1.0),
            low: None,
            high: None,
        };
    }
    let s = (1.0 / xa as f64 - 1.0 / na as f64 + 1.0 / xb as f64 - 1.0 / nb as f64)
        .max(0.0)
        .sqrt();
    let z = normal_inv_cdf(1.0 - alpha / 2.0);
    RatioCi {
        ratio: Some(ratio),
        lift: Some(ratio - 1.0),
        low: Some(ratio * (-z * s).exp()),
        high: Some(ratio * (z * s).exp()),
    }
}

/// Welch z for a difference of means.
pub fn welch_z(mean_a: f64, var_a: f64, n_a: u64, mean_b: f64, var_b: f64, n_b: u64) -> f64 {
    if n_a < 2 || n_b < 2 {
        return 0.0;
    }
    let se = (var_a / n_a as f64 + var_b / n_b as f64).sqrt();
    if se > 0.0 {
        (mean_a - mean_b) / se
    } else {
        0.0
    }
}

/// Units per arm to detect a relative change `mde_rel` from `baseline` (two-sided test).
/// `mde_rel = 0.1` means +10% (use a negative value for a drop, as `cohort_stats.py` does).
pub fn required_sample_per_arm(baseline: f64, mde_rel: f64, alpha: f64, power: f64) -> Option<u64> {
    let p1 = baseline;
    let p2 = baseline * (1.0 + mde_rel);
    if !(0.0..1.0).contains(&p1)
        || p1 == 0.0
        || !(0.0..=1.0).contains(&p2)
        || (p1 - p2).abs() < 1e-12
    {
        return None;
    }
    let z = normal_inv_cdf(1.0 - alpha / 2.0) + normal_inv_cdf(power);
    let n = z * z * (p1 * (1.0 - p1) + p2 * (1.0 - p2)) / (p1 - p2).powi(2);
    Some(n.ceil() as u64)
}

/// Smallest relative lift detectable with `n_per_arm` units per arm (bisection).
pub fn mde_for_sample(baseline: f64, n_per_arm: u64, alpha: f64, power: f64) -> Option<f64> {
    if baseline <= 0.0 || baseline >= 1.0 || n_per_arm == 0 {
        return None;
    }
    let max_rel = (1.0 / baseline - 1.0).min(100.0);
    let (mut lo, mut hi) = (1e-6, max_rel);
    if required_sample_per_arm(baseline, hi, alpha, power)? > n_per_arm {
        return None;
    }
    for _ in 0..100 {
        let mid = (lo + hi) / 2.0;
        match required_sample_per_arm(baseline, mid, alpha, power) {
            Some(n) if n <= n_per_arm => hi = mid,
            _ => lo = mid,
        }
    }
    Some(hi)
}

/// Days for `arms` arms of `n_per_arm` units given `daily_traffic` eligible units per day of
/// which `traffic_share` (0..1] enters the test.
pub fn days_to_significance(
    n_per_arm: u64,
    arms: u32,
    daily_traffic: f64,
    traffic_share: f64,
) -> Option<f64> {
    let per_day = daily_traffic * traffic_share.clamp(0.0, 1.0);
    if per_day <= 0.0 {
        return None;
    }
    Some((n_per_arm as f64 * arms.max(1) as f64 / per_day).ceil())
}

/// Benjamini–Hochberg: which tests are rejected at false discovery rate `q`.
pub fn benjamini_hochberg(pvalues: &[f64], q: f64) -> Vec<bool> {
    let m = pvalues.len();
    let mut order: Vec<usize> = (0..m).collect();
    order.sort_by(|a, b| {
        pvalues[*a]
            .partial_cmp(&pvalues[*b])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut k = 0;
    for (rank, &i) in order.iter().enumerate() {
        if pvalues[i] <= (rank + 1) as f64 / m as f64 * q {
            k = rank + 1;
        }
    }
    let mut out = vec![false; m];
    for &i in order.iter().take(k) {
        out[i] = true;
    }
    out
}

/// BH-adjusted p-values (q-values).
pub fn bh_adjusted(pvalues: &[f64]) -> Vec<f64> {
    let m = pvalues.len();
    let mut order: Vec<usize> = (0..m).collect();
    order.sort_by(|a, b| {
        pvalues[*a]
            .partial_cmp(&pvalues[*b])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut adj = vec![0.0; m];
    let mut running = 1.0f64;
    for (rank, &i) in order.iter().enumerate().rev() {
        let v = (pvalues[i] * m as f64 / (rank + 1) as f64).min(1.0);
        running = running.min(v);
        adj[i] = running;
    }
    adj
}

/// One step of a funnel log split.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogSplitStep {
    pub label: String,
    /// ln(step rate A / step rate B).
    pub log_ratio: f64,
    /// Share of the total log gap (sums to 1 when the total is non-zero).
    pub share: f64,
    /// z of the step log ratio.
    pub z: f64,
    /// Conversions lost (positive) or gained (negative) at this step, in A's units.
    pub lost: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogSplit {
    /// ln(conv A / conv B) = Σ step log ratios (exact without zero cells).
    pub total_log: f64,
    /// Conversions A is missing vs B's rate: rate_B × entered_A − passed_A.
    pub node_lost: f64,
    pub steps: Vec<LogSplitStep>,
}

/// Funnel log split (`cohort_stats.py --split --funnel`): ln(lift+1) = Σ ln(stepA/stepB).
/// `a` and `b` are `(label, entered, passed)` per step; each step must enter with the
/// previous step's passers. Zero cells get a +0.5 continuity correction.
pub fn funnel_log_split(a: &[(String, u64, u64)], b: &[(u64, u64)]) -> Option<LogSplit> {
    if a.is_empty() || a.len() != b.len() {
        return None;
    }
    let mut steps = Vec::new();
    for ((label, so, po), (sv, pv)) in a.iter().zip(b) {
        if *so == 0 || *sv == 0 {
            return None;
        }
        let (mut so_f, mut po_f, mut sv_f, mut pv_f) =
            (*so as f64, *po as f64, *sv as f64, *pv as f64);
        if *po == 0 || *pv == 0 {
            so_f += 1.0;
            po_f += 0.5;
            sv_f += 1.0;
            pv_f += 0.5;
        }
        let log = ((po_f / so_f) / (pv_f / sv_f)).ln();
        let var = (1.0 / po_f - 1.0 / so_f + 1.0 / pv_f - 1.0 / sv_f).max(1e-12);
        steps.push(LogSplitStep {
            label: label.clone(),
            log_ratio: log,
            share: 0.0,
            z: log / var.sqrt(),
            lost: None,
        });
    }
    let total_log: f64 = steps.iter().map(|s| s.log_ratio).sum();
    let (so, po) = (a[0].1 as f64, a[a.len() - 1].2 as f64);
    let (sv, pv) = (b[0].0 as f64, b[b.len() - 1].1 as f64);
    let node_lost = pv / sv * so - po;
    for s in &mut steps {
        if total_log.abs() > 1e-9 {
            s.share = s.log_ratio / total_log;
            s.lost = Some(node_lost * s.share);
        }
    }
    Some(LogSplit {
        total_log,
        node_lost,
        steps,
    })
}

/// Scale a window count to a 30-day month.
pub fn per_month(count: f64, window_days: f64) -> f64 {
    if window_days <= 0.0 {
        0.0
    } else {
        count * 30.0 / window_days
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn normal() {
        assert!(close(normal_cdf(0.0), 0.5, 1e-15));
        assert!(close(normal_cdf(1.0), 0.841_344_746_068_542_9, 1e-12));
        assert!(close(normal_cdf(1.96), 0.975_002_104_851_779_5, 1e-12));
        assert!(close(normal_cdf(-3.0), 0.001_349_898_031_630_094_6, 1e-14));
        assert!(close(normal_inv_cdf(0.975), 1.959_963_984_540_054, 1e-9));
        assert!(close(normal_inv_cdf(0.8), 0.841_621_233_572_914_3, 1e-9));
        assert!(close(normal_inv_cdf(0.001), -3.090_232_306_167_813_5, 1e-8));
    }

    #[test]
    fn proportions() {
        let t = two_proportion_z(200, 1000, 150, 1000);
        assert!(close(t.z, 2.9424, 1e-3), "{}", t.z);
        assert!(close(t.p, 0.003_258, 1e-4), "{}", t.p);
        let (lo, hi) = wilson_ci(10, 100, 0.05);
        assert!(
            close(lo, 0.0552, 1e-4) && close(hi, 0.1744, 1e-4),
            "{lo} {hi}"
        );
        let r = ratio_ci(200, 1000, 150, 1000, 0.05);
        assert!(close(r.ratio.unwrap(), 4.0 / 3.0, 1e-12));
        assert!(
            close(r.low.unwrap(), 1.0995, 1e-3) && close(r.high.unwrap(), 1.6169, 1e-3),
            "{r:?}"
        );
    }

    #[test]
    fn sample_size() {
        // cohort_stats.py: ~350 paid orders per arm to see a 20% drop at a 1% rate
        let n = required_sample_per_arm(0.01, -0.2, 0.05, 0.8).unwrap();
        assert!((34_000..=35_500).contains(&n), "{n}");
        let n10 = required_sample_per_arm(0.01, -0.1, 0.05, 0.8).unwrap() as f64 * 0.01;
        assert!((1400.0..=1600.0).contains(&n10));
        // +10% on a 30% baseline
        let n = required_sample_per_arm(0.30, 0.10, 0.05, 0.8).unwrap();
        assert!((3_700..=3_800).contains(&n), "{n}");
        let mde = mde_for_sample(0.30, n, 0.05, 0.8).unwrap();
        assert!(close(mde, 0.10, 0.002), "{mde}");
        assert_eq!(days_to_significance(3_763, 2, 500.0, 1.0), Some(16.0));
    }

    #[test]
    fn bh() {
        assert_eq!(
            benjamini_hochberg(&[0.001, 0.2, 0.9], 0.1),
            vec![true, false, false]
        );
        assert_eq!(
            benjamini_hochberg(&[0.01, 0.02, 0.03, 0.5], 0.05),
            vec![true, true, true, false]
        );
        let adj = bh_adjusted(&[0.01, 0.02, 0.03, 0.5]);
        assert!(
            close(adj[0], 0.04, 1e-12) && close(adj[2], 0.04, 1e-12) && close(adj[3], 0.5, 1e-12)
        );
    }

    #[test]
    fn log_split() {
        // cohort_stats.py selftest: loss lives entirely in checkout>paid
        let a = vec![
            ("cart>checkout".to_string(), 10_000, 5_000),
            ("checkout>paid".to_string(), 5_000, 800),
        ];
        let b = vec![(10_000, 5_000), (5_000, 1_000)];
        let s = funnel_log_split(&a, &b).unwrap();
        assert!(close(s.node_lost, 200.0, 1e-9));
        assert!(close(s.steps[1].lost.unwrap(), 200.0, 1e-6));
        assert!(close(s.steps[0].lost.unwrap(), 0.0, 1e-6));
        assert!(close(s.total_log, (0.08f64 / 0.1).ln(), 1e-12));
    }
}
