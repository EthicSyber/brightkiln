//! `num::stats`, `num::random` and `num::noise`: distributions against 60-digit values (`scripts/gen_num_stats_reference.py`), tests and fits against NIST's datasets, SciPy's
//! results and all orders counted one by one, random numbers against NumPy's and against the distributions they come from, and any numbers at all
//! (`tests/support/stats_checks.rs`).

use brightkiln::num::noise::Noise;
use brightkiln::num::random::Generator;
use brightkiln::num::stats::*;
use brightkiln::num::{Array, Element, NumError};
use brightkiln::ErrorKind;
use proptest::prelude::*;
use std::collections::BTreeMap;

#[path = "support/stats_checks.rs"]
mod checks;

fn near(what: &str, got: f64, want: f64, by: f64) {
    assert!(got == want || (got - want).abs() <= by * want.abs(), "{what}: {got:e}, not {want:e}");
}

fn all_near(what: &str, got: &[f64], want: &[f64], by: f64) {
    assert_eq!(got.len(), want.len(), "{what}");
    got.iter().zip(want).for_each(|(&g, &w)| near(what, g, w, by));
}

fn array(v: &[f64]) -> Array<f64> {
    v.to_vec().into()
}

fn read(name: &str) -> String {
    std::fs::read_to_string(format!("{}/tests/assets/num/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn distributions_against_exact_values() -> Result<(), NumError> {
    let mut worst: BTreeMap<&str, f64> = BTreeMap::new();
    let text = read("distributions.txt");
    for line in text.lines() {
        let (name, rest) = line.split_once(' ').unwrap();
        let v: Vec<f64> = rest.split(' ').map(|h| f64::from_bits(u64::from_str_radix(h, 16).unwrap())).collect();
        let (a, b, x) = (v[0], v[1], v[2]);
        let d = match name {
            "normal" => Distribution::normal(a, b)?,
            "gamma" => Distribution::gamma(a, b)?,
            "beta" => Distribution::beta(a, b)?,
            "student_t" => Distribution::student_t(a)?,
            "f" => Distribution::f(a, b)?,
            "binomial" => Distribution::binomial(a as u64, b)?,
            "poisson" => Distribution::poisson(a)?,
            _ => panic!("{name}"),
        };
        for (got, want) in [(d.pdf(x), v[3]), (d.cdf(x), v[4]), (d.sf(x), v[5])] {
            if want < 1e-300 {
                assert!(got < 1e-299, "{line}: {got:e}");
                continue;
            }
            let far = (got - want).abs() / want;
            let w = worst.entry(name).or_default();
            *w = w.max(far);
        }
        for p in [v[4], v[5], 0.5, 1e-9] {
            checks::distribution(&d, x, p);
        }
    }
    assert!(worst.len() == 7 && worst.values().all(|&w| w < 1e-14), "{worst:?}");
    Ok(())
}

#[test]
fn the_other_distributions_and_their_ends() -> Result<(), NumError> {
    let e = Distribution::exponential(2.0)?;
    all_near(
        "exponential",
        &[e.pdf(1.0), e.cdf(1.0), e.sf(200.0)],
        &[0.303_265_329_856_316_7, 0.393_469_340_287_366_6, 3.720_075_976_020_836e-44],
        1e-15,
    );
    let c = Distribution::chi_squared(5.0)?;
    all_near("chi-squared", &[c.sf(11.070_497_693_516_351), c.quantile(0.95)], &[0.05, 11.070_497_693_516_351], 1e-14);
    let u = Distribution::uniform(-1.0, 3.0)?;
    assert_eq!(
        [u.pdf(0.0), u.pdf(4.0), u.cdf(0.0), u.quantile(0.75), u.mean(), u.var()],
        [0.25, 0.0, 0.25, 2.0, 1.0, 4.0 / 3.0]
    );
    // (the mean and the variance, where there are any)
    let many = [
        (Distribution::normal(3.0, 2.0)?, 3.0, 4.0),
        (Distribution::gamma(3.0, 2.0)?, 6.0, 12.0),
        (Distribution::beta(2.0, 6.0)?, 0.25, 12.0 / (64.0 * 9.0)),
        (Distribution::student_t(5.0)?, 0.0, 5.0 / 3.0),
        (Distribution::student_t(1.5)?, 0.0, f64::INFINITY),
        (Distribution::f(4.0, 10.0)?, 1.25, 2.0 * 100.0 * 12.0 / (4.0 * 64.0 * 6.0)),
        (Distribution::binomial(10, 0.25)?, 2.5, 1.875),
        (Distribution::poisson(7.0)?, 7.0, 7.0),
        (c, 5.0, 10.0),
        (e, 2.0, 4.0),
    ];
    for (d, mean, var) in many {
        all_near(&format!("{d:?}"), &[d.mean(), d.var(), d.std()], &[mean, var, var.sqrt()], 1e-15);
        let (low, high) = d.support();
        assert_eq!([d.cdf(high), d.sf(high), d.quantile(0.0), d.quantile(1.0)], [1.0, 0.0, low, high], "{d:?}");
        assert!(d.cdf(f64::NAN).is_nan() && d.quantile(f64::NAN).is_nan() && d.quantile(1.1).is_nan());
        assert_eq!([d.cdf(-1e300), d.pdf(f64::INFINITY)], [0.0, 0.0], "{d:?}");
    }
    assert!(Distribution::student_t(1.0)?.mean().is_nan());
    // 3 or fewer heads of 10; the quantile is the first number that has as much
    let b = Distribution::binomial(10, 0.5)?;
    assert_eq!((b.cdf(3.5), b.pdf(3.5), b.quantile(0.171_875), b.quantile(0.172)), (b.cdf(3.0), 0.0, 3.0, 4.0));
    let nan = f64::NAN;
    for bad in [
        Distribution::normal(0.0, 0.0),
        Distribution::normal(nan, 1.0),
        Distribution::uniform(1.0, 1.0),
        Distribution::exponential(-1.0),
        Distribution::gamma(0.0, 1.0),
        Distribution::beta(1.0, nan),
        Distribution::student_t(f64::INFINITY),
        Distribution::binomial(3, 1.5),
        Distribution::poisson(-1.0),
    ] {
        assert_eq!(bad.unwrap_err().kind, ErrorKind::Invalid);
    }
    Ok(())
}

#[test]
fn datasets_of_nist() -> Result<(), NumError> {
    let text = read("nist.txt");
    let find = |name: &str, what: &str| -> Vec<Vec<f64>> {
        let start = format!("{name} {what} ");
        text.lines()
            .filter_map(|l| l.strip_prefix(&start))
            .map(|l| l.split(' ').map(|v| v.parse().unwrap()).collect())
            .collect()
    };
    // (the last ones have 13 digits in common: what an f64 can still tell apart is about a thousandth of their differences)
    for (name, by) in [("SiRstv", 1e-12), ("AtmWtAg", 1e-9), ("SmLs01", 1e-13), ("SmLs04", 1e-9), ("SmLs07", 1e-2)] {
        let groups: Vec<Array<f64>> = find(name, "group").into_iter().map(Array::from).collect();
        let test = anova(&groups.iter().collect::<Vec<_>>())?;
        near(name, test.statistic, find(name, "certified-f")[0][0], by);
        assert_eq!(test.df as usize, groups.len() - 1);
    }
    let [x, y] = ["x", "y"].map(|what| array(&find("Norris", what)[0]));
    let want = &find("Norris", "certified")[0];
    let f = linear_fit(&x, &y)?;
    all_near("Norris", &[f.intercept, f.slope, f.intercept_error, f.slope_error], &want[..4], 1e-11);
    let r = regression(&x.reshape(&[36, 1])?, &y, true)?;
    let mut got = r.coefficients.to_vec();
    got.extend(r.errors.iter().chain([r.residual_std, r.r_squared, r.f]));
    all_near("Norris", &got, want, 1e-11);
    // Longley's is known for its columns that nearly make up one another
    let columns = find("Longley", "x");
    let x = Array::from_fn(&[16, 6], |i| columns[i[1]][i[0]])?;
    let r = regression(&x, &array(&find("Longley", "y")[0]), true)?;
    let mut got = r.coefficients.to_vec();
    got.extend(r.errors.iter().chain([r.residual_std, r.r_squared, r.f]));
    all_near("Longley", &got, &find("Longley", "certified")[0], 1e-9);
    assert_eq!(r.df, 9);
    near("Longley", r.adjusted_r_squared, 0.992_465_01, 1e-8);
    near("Longley", r.p.get(&[4]).unwrap(), 0.000_944_37, 1e-5);
    Ok(())
}

const A: [f64; 7] = [1.1, 2.9, 3.4, 4.2, 5.0, 6.1, 7.7];
const B: [f64; 9] = [2.3, 3.1, 4.4, 6.5, 8.8, 9.0, 11.2, 12.1, 13.5];
const C: [f64; 8] = [1.0, 2.0, 2.0, 3.0, 3.0, 3.0, 4.0, 5.0];
const D: [f64; 9] = [2.0, 3.0, 3.0, 4.0, 4.0, 5.0, 5.0, 6.0, 7.0];

/// What SciPy 1.x gives.
#[test]
fn tests_as_scipy_has_them() -> Result<(), NumError> {
    let (a, b, c, d) = (array(&A), array(&B), array(&C), array(&D));
    let first = b.slice(&[(0..7).into()])?;
    let check = |what: &str, t: Test, statistic: f64, p: f64| {
        all_near(what, &[t.statistic, t.p], &[statistic, p], 1e-12);
    };
    let sides = [Side::Both, Side::Less, Side::Greater];
    let t = [0.152_955_776_431_836_2, 0.923_522_111_784_082, 0.076_477_888_215_918_1];
    let same = [0.056_105_707_401_118_45, 0.028_052_853_700_559_224, 0.971_947_146_299_440_8];
    let welch = [0.043_492_554_191_482_49, 0.021_746_277_095_741_246, 0.978_253_722_904_258_7];
    let pairs = [0.006_144_256_511_957_456, 0.003_072_128_255_978_728, 0.996_927_871_744_021_3];
    let ranks = [0.090_734_265_734_265_74, 0.045_367_132_867_132_87, 0.964_423_076_923_076_9];
    let ties = [0.069_350_454_381_817_22, 0.034_675_227_190_908_61, 0.972_209_021_510_338_6];
    let signed = [(5.0, 0.156_25), (23.0, 0.945_312_5), (23.0, 0.078_125)];
    let signed_ties = [0.175_834_039_182_613_42, 0.087_917_019_591_306_71, 0.912_082_980_408_693_3];
    for (i, side) in sides.into_iter().enumerate() {
        check("t", t_test(&a, 3.0, side)?, 1.635_999_494_412_789_8, t[i]);
        check("two", t_test_two(&a, &b, true, side)?, -2.082_626_337_613_086, same[i]);
        let w = t_test_two(&a, &b, false, side)?;
        check("Welch", w, -2.241_760_142_622_033_5, welch[i]);
        near("Welch", w.df, 12.710_750_027_158_278, 1e-13);
        check("pairs", t_test_pairs(&a, &first, side)?, -4.130_398_851_458_675, pairs[i]);
        check("Mann-Whitney", mann_whitney(&a, &b, side)?, 15.0, ranks[i]);
        check("Mann-Whitney, equal ones", mann_whitney(&c, &d, side)?, 17.0, ties[i]);
        check("Wilcoxon", wilcoxon(&a.sub(3.05)?, side)?, signed[i].0, signed[i].1);
        check("Wilcoxon, equal ones", wilcoxon(&c.sub(3.5)?, side)?, 8.5, signed_ties[i]);
    }
    let (low, high) = mean_interval(&a, 0.9)?;
    all_near("interval", &[low, high], &[2.747_860_611_097_38, 5.937_853_674_616_905], 1e-13);
    check("variance", anova(&[&a, &b, &c])?, 6.986_804_599_018_273, 0.004_720_933_032_409_339);
    check(
        "one sample",
        ks_test(&a, &Distribution::normal(3.0, 2.0)?)?,
        0.337_204_051_304_484_66,
        0.327_304_706_882_631_8,
    );
    check("two samples", ks_test_two(&a, &b)?, 5.0 / 9.0, 0.126_748_251_748_251_74);
    let table = Array::new(&[2, 2], vec![12, 5, 3, 9])?;
    check("table", chi_squared_table(&table, false)?.test, 5.854_831_932_773_11, 0.015_534_341_414_683_461);
    check("table, corrected", chi_squared_table(&table, true)?.test, 4.171_457_749_766_574, 0.041_110_414_194_306_94);
    let table = chi_squared_table(&Array::new(&[2, 3], vec![10, 20, 30, 6, 9, 17])?, true)?;
    check("table of 6", table.test, 0.271_574_651_504_035_04, 0.873_028_283_380_073);
    assert_eq!((table.test.df, table.expected.sum()?), (2.0, 92.0));
    let counts = Array::from(vec![16, 18, 16, 14, 12, 12]);
    let expected = array(&[16.0, 16.0, 16.0, 16.0, 16.0, 8.0]);
    check("counts", chi_squared_test(&counts, Some(&expected))?, 3.5, 0.623_387_627_749_582_2);
    let f = linear_fit(&a, &first)?;
    let got = [f.slope, f.intercept, f.r, f.p, f.slope_error, f.intercept_error];
    let want = [
        1.490_912_762_520_193_7,
        -0.003_392_568_659_128_514_2,
        0.967_226_369_951_615_8,
        0.000_366_941_829_354_978_5,
        0.175_036_469_118_704_32,
        0.837_670_798_653_180_1,
    ];
    all_near("line", &got, &want, 1e-11);
    let r = pearson(&a, &first)?;
    all_near("Pearson", &[r.r, r.p], &want[2..4], 1e-12);
    let r = spearman(&c, &d.slice(&[(0..8).into()])?)?;
    all_near("Spearman", &[r.r, r.p], &[0.962_575_204_125_598_4, 0.000_127_393_658_712_240_3], 1e-12);
    let s = describe(&b)?;
    let want = [7.877_777_777_777_776, 4.039_114_314_357_102, -0.071_274_804_416_147_97, -1.372_700_715_185_538_6];
    all_near("summary", &[s.mean, s.std, s.skew, s.kurtosis], &want, 1e-13);
    assert_eq!([s.min, s.quarter, s.median, s.three_quarters, s.max], [2.3, 4.4, 8.8, 11.2, 13.5]);
    Ok(())
}

/// The exact chances, against all orders there are.
#[test]
fn exact_chances_by_counting() -> Result<(), NumError> {
    for (m, n) in [(1, 1), (1, 5), (3, 4), (5, 2), (4, 6), (6, 6)] {
        // every way to choose which places of m + n the first sample has
        let ways: Vec<(f64, f64)> = (0u32..1 << (m + n))
            .filter(|w| w.count_ones() == m)
            .map(|w| {
                let place = |first: bool| {
                    Array::from((0..m + n).filter(|i| (w >> i & 1 == 1) == first).map(f64::from).collect::<Vec<_>>())
                };
                let (a, b) = (place(true), place(false));
                (mann_whitney(&a, &b, Side::Greater).unwrap().statistic, ks_test_two(&a, &b).unwrap().statistic)
            })
            .collect();
        for w in (0u32..1 << (m + n)).filter(|w| w.count_ones() == m).step_by(7) {
            let place = |first: bool| {
                Array::from((0..m + n).filter(|i| (w >> i & 1 == 1) == first).map(f64::from).collect::<Vec<_>>())
            };
            let (a, b) = (place(true), place(false));
            let (u, k) = (mann_whitney(&a, &b, Side::Greater)?, ks_test_two(&a, &b)?);
            let part =
                |f: &dyn Fn(&(f64, f64)) -> bool| ways.iter().filter(|w| f(w)).count() as f64 / ways.len() as f64;
            near("Mann-Whitney", u.p, part(&|w| w.0 >= u.statistic), 1e-14);
            near("less", mann_whitney(&a, &b, Side::Less)?.p, part(&|w| w.0 <= u.statistic), 1e-14);
            near("Kolmogorov-Smirnov", k.p, part(&|w| w.1 >= k.statistic - 1e-9), 1e-14);
        }
    }
    let n = 10u32;
    let sums: Vec<u32> = (0u32..1 << n).map(|w| (1..=n).filter(|r| w >> (r - 1) & 1 == 1).sum()).collect();
    for w in (0u32..1 << n).step_by(37) {
        let d = Array::from(
            (1..=n).map(|r| if w >> (r - 1) & 1 == 1 { f64::from(r) } else { -f64::from(r) }).collect::<Vec<_>>(),
        );
        let over = sums.iter().filter(|&&s| s >= sums[w as usize]).count() as f64 / sums.len() as f64;
        near("Wilcoxon", wilcoxon(&d, Side::Greater)?.p, over, 1e-14);
    }
    Ok(())
}

/// The chance that the largest distance of `n` numbers is `d` or more: exact values, and where they are too much work, SciPy's (which are off by a few in the sixth digit there).
#[test]
fn kolmogorovs_distribution() -> Result<(), NumError> {
    for (n, d, p, by) in [
        (5, 0.4, 0.3088, 1e-13),
        (5, 0.15, 0.9988, 1e-13),
        (5, 0.12, 0.999_987_712, 1e-13),
        (50, 0.12, 0.433_767_966_131_023_3, 1e-12),
        (200, 0.05, 0.680_262_725_439_577_2, 1e-12),
        (1000, 0.03, 0.322_690_246_413_309_4, 1e-12),
        (1000, 0.09, 1.691_177_598_443_478_7e-7, 1e-11),
        (3000, 0.02, 0.178_898_137_632_083_48, 1e-11),
        (20_000, 0.01, 0.036_386_039_052_487_27, 1e-6),
        (300_000, 0.0015, 0.508_975_897_300_076_8, 1e-6),
        (300_000, 0.004, 0.000_135_093_081_940_254_4, 1e-7),
    ] {
        // numbers of which the first is `d` too far on, and none further
        let a = Array::from_fn(&[n], |i| (i[0] as f64 / n as f64 + d).min(1.0))?;
        let t = ks_test(&a, &Distribution::uniform(0.0, 1.0)?)?;
        near("the distance", t.statistic, d, 1e-10);
        near(&format!("{n} numbers, {d}"), t.p, p, if n > 5 { f64::max(by, 1e-9) } else { by });
    }
    Ok(())
}

#[test]
fn summaries() -> Result<(), NumError> {
    let a = Array::new(&[2, 5], vec![3, 1, 4, 1, 5, 9, 2, 6, 5, 3])?;
    assert_eq!((a.median()?, a.quantile(0.9)?), (3.5, 6.299_999_999_999_999));
    assert_eq!(a.median_axis(1)?.to_vec(), [3.0, 5.0]);
    assert_eq!(a.median_axis(0)?.to_vec(), [6.0, 1.5, 5.0, 3.0, 4.0]);
    assert_eq!(a.quantile_axis(0.25, -1)?.to_vec(), [1.0, 3.0]);
    assert!(array(&[1.0, f64::NAN]).median()?.is_nan());
    assert_eq!(array(&[f64::INFINITY; 3]).median()?, f64::INFINITY);
    let one = describe(&Array::from(vec![7u8]))?;
    assert!(one.std.is_nan() && one.skew.is_nan() && one.median == 7.0);
    let h = histogram(&a, &Bins::Auto)?;
    assert_eq!(
        (h.counts.to_vec(), h.edges.to_vec()),
        (vec![3, 3, 2, 1, 1], vec![1.0, 2.6, 4.2, 5.800_000_000_000_001, 7.4, 9.0])
    );
    let h = histogram(&a, &Bins::Edges(vec![2.0, 3.0, 5.0]))?;
    assert_eq!((h.counts.to_vec(), h.density()?.to_vec()), (vec![1, 5], vec![1.0 / 6.0, 5.0 / 12.0]));
    assert_eq!(histogram(&a, &Bins::Range(2, 0.0, 6.0))?.counts.to_vec(), [3, 6]);
    assert_eq!(histogram(&array(&[2.0; 3]), &Bins::Count(2))?.edges.to_vec(), [1.5, 2.0, 2.5]);
    assert_eq!(histogram(&array(&[]), &Bins::Auto)?.counts.to_vec(), [0]);
    let m = Array::new(&[2, 3], vec![1.0, 2.0, 4.0, 1.0, 0.0, -4.0])?;
    assert!(covariance(&m, 1)?
        .close(&Array::new(&[2, 2], vec![7.0, -12.0, -12.0, 21.0])?.div(3.0)?, 1e-15, 0.0)?
        .all());
    let r = -12.0 / f64::sqrt(147.0);
    assert!(correlations(&m)?.close(&Array::new(&[2, 2], vec![1.0, r, r, 1.0])?, 1e-15, 0.0)?.all());
    Ok(())
}

#[test]
fn what_cannot_be_done_is_an_error() {
    let (none, one, two) = (array(&[]), array(&[1.0]), array(&[1.0, 2.0]));
    #[track_caller]
    fn bad<T>(r: Result<T, NumError>) {
        assert_eq!(r.err().map(|e| e.kind), Some(ErrorKind::Invalid));
    }
    bad(none.median());
    bad(two.quantile(1.5));
    bad(two.quantile(f64::NAN));
    bad(describe(&none));
    bad(t_test(&one, 0.0, Side::Both));
    bad(t_test_pairs(&two, &one, Side::Both));
    bad(pearson(&one, &one));
    bad(linear_fit(&array(&[3.0, 3.0]), &two));
    bad(anova(&[&two]));
    bad(anova(&[&one, &one]));
    bad(wilcoxon(&array(&[0.0, 0.0]), Side::Both));
    bad(mean_interval(&two, 1.0));
    bad(ks_test(&two, &Distribution::poisson(3.0).unwrap()));
    bad(chi_squared_test(&two, Some(&two.mul(2.0).unwrap())));
    bad(chi_squared_table(&two, false));
    bad(chi_squared_table(&Array::<f64>::zeros(&[2, 2]).unwrap(), false));
    bad(covariance(&two, 1));
    // more coefficients than rows; a column that is twice another; one that is always the same
    let x = Array::new(&[4, 2], vec![1.0, 2.0, 2.0, 4.0, 4.0, 8.0, 5.0, 10.0]).unwrap();
    let y = array(&[1.0, 2.0, 3.0, 5.0]);
    bad(regression(&x.slice(&[(0..2).into()]).unwrap(), &two, true));
    bad(regression(&x, &y, true));
    bad(regression(&Array::from_fn(&[4, 1], |_| 0.1).unwrap(), &y, true));
    for bins in [Bins::Count(0), Bins::Edges(vec![1.0]), Bins::Edges(vec![2.0, 1.0]), Bins::Range(3, 2.0, 1.0)] {
        bad(histogram(&two, &bins));
    }
    bad(histogram(&array(&[1.0, f64::INFINITY]), &Bins::Auto));
    bad(RunningQuantiles::with_size(3));
    bad(Noise::new(1).layered(0));
    bad(Noise::new(1).grid(&[2, 2], &[0.0], 1.0));
    bad(Generator::new(1).sample(3, 4));
    bad(Generator::new(1).integers(&[2], 3, 3));
    bad(Generator::new(1).weighted(&[0.0, 0.0], 1));
    bad(Generator::new(1).weighted(&[1.0, -1.0], 1));
}

#[test]
fn running_statistics() -> Result<(), NumError> {
    let mut g = Generator::new(4);
    for d in [Distribution::normal(5.0, 2.0)?, Distribution::exponential(1.0)?, Distribution::student_t(1.5)?] {
        let a = g.array(&[200_000], &d)?;
        let (mut whole, mut parts) = (RunningQuantiles::new(), RunningQuantiles::new());
        whole.extend(a.iter());
        for part in 0..8 {
            let mut p = RunningQuantiles::new();
            p.extend(a.slice(&[(part * 25_000..(part + 1) * 25_000).into()])?.iter());
            parts.merge(&p);
        }
        let mut sorted = a.to_vec();
        sorted.sort_by(f64::total_cmp);
        for r in [&whole, &parts] {
            assert_eq!(r.count(), 200_000);
            assert_eq!([r.quantile(0.0), r.quantile(1.0)], [sorted[0], sorted[199_999]]);
            for q in [1e-4, 0.001, 0.01, 0.1, 0.25, 0.5, 0.75, 0.9, 0.99, 0.999, 0.9999] {
                let x = r.quantile(q);
                let under = sorted.partition_point(|&v| v <= x) as f64 / 200_000.0;
                // the group at q has 4 q (1 - q) / 200 of the numbers at most
                assert!((under - q).abs() < 0.008 * q * (1.0 - q) + 1e-5, "{d:?}: {q} is {x}, which {under} are under");
                assert!((r.part_under(x) - q).abs() < 1e-4, "{q}: {}", r.part_under(x));
            }
        }
        let (r, s) = (a.iter().collect::<Running>(), describe(&a)?);
        all_near("running", &[r.mean(), r.std(1), r.skew(), r.kurtosis()], &[s.mean, s.std, s.skew, s.kurtosis], 1e-10);
        assert_eq!([r.min(), r.max()], [s.min, s.max]);
    }
    let none = Running::new();
    assert!(none.mean().is_nan() && none.var(0).is_nan() && RunningQuantiles::new().quantile(0.5).is_nan());
    let mut q = RunningQuantiles::new();
    q.extend([1.0, 2.0, 4.0]);
    assert_eq!(
        [q.quantile(0.25), q.quantile(0.5), q.quantile(0.75), q.part_under(0.0), q.part_under(4.0)],
        [1.5, 2.0, 3.0, 0.0, 1.0]
    );
    q.push(f64::NAN);
    assert!(q.quantile(0.5).is_nan() && q.count() == 4);
    Ok(())
}

/// NumPy's `default_rng(seed).bit_generator.random_raw(5)` and then `random()`.
#[test]
fn raw_numbers_as_numpy_draws_them() {
    let known: [(u64, [u64; 5], f64); 3] = [
        (
            0,
            [11749869230777074271, 4976686463289251617, 755828109848996024, 304881062738325533, 15002187965291974971],
            0.912_755_577_277_721_7,
        ),
        (
            12345,
            [4193609425186963869, 5843160025838961886, 14708796524633321433, 12474696839993944336, 7214697784736971533],
            0.332_813_927_866_384_53,
        ),
        (
            u64::MAX,
            [12544278110101001871, 15593249672699323225, 136562751618339402, 16501869284920798641, 2378988675683841820],
            0.318_838_510_267_287_4,
        ),
    ];
    for (seed, raw, part) in known {
        let mut g = Generator::new(seed);
        assert_eq!(raw.map(|_| g.next_u64()), raw);
        assert_eq!(g.fraction(), part);
    }
    // `SeedSequence(seed).spawn(4)[index]`
    for (seed, index, raw) in [
        (7, 1, [8865173266238536338, 1098352469356231332]),
        ((1 << 40) + 5, 3, [2456868162269120172, 10605966988287297560]),
    ] {
        let mut g = Generator::stream(seed, index);
        assert_eq!([g.next_u64(), g.next_u64()], raw);
    }
    // a state goes on where it was
    let mut g = Generator::stream(1, 7);
    g.normal();
    let mut same = Generator::from_state(g.state());
    assert_eq!((g.next_u64(), g.next_u64()), (same.next_u64(), same.next_u64()));
    assert_ne!(Generator::stream(1, 7).next_u64(), Generator::stream(1, 8).next_u64());
}

/// Many draws of each distribution, with the test for it. The seed is fixed, so this gives the same every time.
#[test]
fn draws_follow_their_distributions() -> Result<(), NumError> {
    let mut g = Generator::new(2);
    for d in [
        Distribution::normal(-3.0, 0.5)?,
        Distribution::uniform(2.0, 5.0)?,
        Distribution::exponential(4.0)?,
        Distribution::gamma(0.3, 2.0)?,
        Distribution::gamma(40.0, 0.1)?,
        Distribution::beta(0.5, 0.4)?,
        Distribution::beta(3.0, 20.0)?,
        Distribution::student_t(2.5)?,
        Distribution::chi_squared(6.0)?,
        Distribution::f(4.0, 9.0)?,
    ] {
        let p = ks_test(&g.array(&[60_000], &d)?, &d)?.p;
        assert!(p > 0.001, "{d:?}: {p}");
    }
    for d in [
        Distribution::binomial(7, 0.3)?,
        Distribution::binomial(500, 0.96)?,
        Distribution::binomial(3_000_000_000, 0.4)?,
        Distribution::poisson(0.7)?,
        Distribution::poisson(80.0)?,
        Distribution::poisson(1e7)?,
    ] {
        // counts between some of its quantiles
        let mut edges: Vec<f64> = (1..20).map(|i| d.quantile(f64::from(i) / 20.0)).collect();
        edges.dedup();
        let mut counts = vec![0i64; edges.len() + 1];
        g.array(&[60_000], &d)?.iter().for_each(|x| counts[edges.partition_point(|&e| e < x)] += 1);
        let mut parts: Vec<f64> = edges.iter().map(|&e| d.cdf(e)).chain([1.0]).collect();
        (1..parts.len()).rev().for_each(|i| parts[i] -= parts[i - 1]);
        let expected = array(&parts).mul(60_000.0)?;
        let p = chi_squared_test(&counts.into(), Some(&expected))?.p;
        assert!(p > 0.001, "{d:?}: {p}");
    }
    let even = |counts: Vec<i64>| chi_squared_test(&counts.into(), None).unwrap().p;
    let mut counts = vec![0; 24];
    let mut weights = vec![0i64; 4];
    let mut picked = vec![0i64; 10];
    for _ in 0..24_000 {
        let mut order = [0, 1, 2, 3];
        g.shuffle(&mut order);
        let place = order
            .iter()
            .enumerate()
            .fold(0, |p, (i, &x)| p * (4 - i) + order[i + 1..].iter().filter(|&&y| y < x).count());
        counts[place] += 1;
        g.weighted(&[1.0, 0.0, 2.0, 5.0], 1)?.iter().for_each(|&i| weights[i as usize] += 1);
        g.sample(10, 3)?.iter().for_each(|&i| picked[i as usize] += 1);
    }
    assert!(even(counts) > 0.001 && even(picked) > 0.001);
    assert_eq!(weights.remove(1), 0);
    let p = chi_squared_test(&weights.into(), Some(&array(&[3000.0, 6000.0, 15_000.0])))?.p;
    assert!(p > 0.001, "{p}");
    Ok(())
}

#[test]
fn noise_is_smooth_and_has_no_pattern() -> Result<(), NumError> {
    let n = Noise::new(5);
    let layered = n.layered(6)?;
    // 0 at whole places, as far as an i64 goes and beyond
    for x in [0.0, -3.0, 1e15, -9e18, 1e300] {
        assert_eq!([n.at(x), n.at_2(x, 7.0), n.at_3(7.0, x, -1.0)], [0.0; 3]);
    }
    let a = n.grid(&[300, 300], &[-9.0, 4.0], 0.37)?;
    let s = describe(&a)?;
    assert!(s.mean.abs() < 0.01 && s.std > 0.25 && s.std < 0.35 && s.min < -0.8 && s.max > 0.8, "{s:?}");
    // neither a shift by 256, where Perlin's own begins again, nor another seed, nor the axes turned round give the same
    let others = [
        n.grid(&[300, 300], &[247.0, 4.0], 0.37)?,
        Noise::new(6).grid(&[300, 300], &[-9.0, 4.0], 0.37)?,
        a.transpose(),
    ];
    for b in others {
        let r = pearson(&a, &b)?.r;
        assert!(r.abs() < 0.02, "{r}");
    }
    let (x, y, z) = (3.3, -8.7, 0.21);
    assert_eq!(layered.grid(&[1, 1, 1], &[z, y, x], 1.0)?.item(), Some(layered.at_3(x, y, z)));
    // the slope and the bend go on smoothly over whole places
    for k in 0..200 {
        let (x, y) = (f64::from(k), 0.37 * f64::from(k));
        let h = 1e-3;
        let f = |d: f64| n.at_2(x + d, y);
        let slope = |d: f64| (f(d + h) - f(d - h)) / (2.0 * h);
        let bend = |d: f64| (f(d + h) - 2.0 * f(d) + f(d - h)) / (h * h);
        assert!(
            (slope(h) - slope(-h)).abs() < 0.1 * h.sqrt() && (bend(2.0 * h) - bend(-2.0 * h)).abs() < 1.0,
            "{x}, {y}"
        );
    }
    Ok(())
}

#[test]
fn the_same_bits_on_every_system() -> Result<(), NumError> {
    fn mix<T: Element>(sum: &mut u64, a: impl IntoIterator<Item = T>, bits: impl Fn(T) -> u64) {
        for x in a {
            *sum = (*sum ^ bits(x)).wrapping_mul(0x0100_0000_01B3).rotate_left(23);
        }
    }
    let float = |x: f64| (x + 0.0).to_bits();
    let mut sums = [0u64; 4];
    let [draws, chances, tests, noise] = &mut sums;
    let mut g = Generator::new(39);
    for d in [
        Distribution::normal(1.0, 3.0)?,
        Distribution::exponential(4.0)?,
        Distribution::gamma(0.3, 2.0)?,
        Distribution::beta(0.5, 0.4)?,
        Distribution::beta(300.0, 20.0)?,
        Distribution::student_t(2.5)?,
        Distribution::f(4.0, 9.0)?,
        Distribution::binomial(5000, 0.3)?,
        Distribution::poisson(80.0)?,
    ] {
        let a = g.array(&[1000], &d)?;
        mix(draws, a.iter(), float);
        for x in a.iter() {
            let p = g.fraction();
            mix(chances, [d.pdf(x), d.cdf(x), d.sf(x), d.quantile(p), d.quantile_above(p * 1e-9)], float);
        }
        let b = g.array(&[150], &d)?;
        let some = a.slice(&[(0..150).into()])?;
        for t in [
            t_test_two(&a, &b, false, Side::Both)?,
            mann_whitney(&a, &b, Side::Less)?,
            ks_test_two(&a, &b)?,
            anova(&[&a, &b, &some])?,
            ks_test(&some, &Distribution::normal(0.0, 5.0)?)?,
        ] {
            mix(tests, [t.statistic, t.p], float);
        }
        let r = regression(
            &g.array(&[50, 3], &d)?.add(g.array(&[50, 3], &Distribution::normal(0.0, 1.0)?)?)?,
            &b.slice(&[(0..50).into()])?,
            true,
        )?;
        mix(tests, r.coefficients.iter().chain(r.errors.iter()).chain(r.p.iter()), float);
        let s = describe(&a)?;
        mix(tests, [s.mean, s.std, s.median, s.skew, s.kurtosis], float);
        let mut q = RunningQuantiles::new();
        q.extend(a.iter());
        mix(tests, [0.01, 0.5, 0.99].map(|p| q.quantile(p)), float);
    }
    let n = Noise::new(39).layered(4)?;
    mix(noise, n.grid(&[500], &[-20.0], 0.173)?.iter(), float);
    mix(noise, n.grid(&[40, 40], &[-20.0, 1e5], 0.173)?.iter(), float);
    mix(noise, n.grid(&[12, 12, 12], &[-20.0, 0.0, 3.0], 0.173)?.iter(), float);
    mix(draws, g.integers(&[100], -5, 1 << 40)?.iter(), |x| x as u64);
    mix(draws, g.sample(1000, 100)?.into_iter().chain(g.weighted(&[1.0, 2.5, 0.1], 100)?), |x| x as u64);
    // draws, chances, tests, noise
    let want = [0x9134_7A51_AE2E_5401, 0xD9C3_C13E_72A3_1371, 0x0B61_C6A9_E5B5_4C06, 0xC5BC_1482_77AB_52DF];
    assert_eq!(sums, want, "{}", sums.map(|s| format!("{s:#018X}")).join(", "));
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 4000, ..ProptestConfig::default() })]

    #[test]
    fn any_numbers(bytes in prop::collection::vec(any::<u8>(), 1..200)) {
        checks::run(&bytes);
    }
}
