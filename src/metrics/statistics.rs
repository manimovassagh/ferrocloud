//! Statistics over periods: points gathered into buckets of `period`
//! seconds, and the count, sum, average, smallest, largest or a
//! percentile of each.
//!
//! Percentiles are worked out from the points: a point that holds one
//! value is exact; one that holds several counts as their average.

use super::records::Point;

/// What one period's points add up to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bucket {
    /// When the period starts, in seconds since 1970.
    pub start: u64,
    pub count: f64,
    pub sum: f64,
    pub min: f64,
    pub max: f64,
    /// Each point's value (its average) and how many values it holds.
    values: Vec<(f64, f64)>,
}

/// Gathers points into periods of `period` seconds, counted from 1970.
/// Periods with no points are left out.
pub fn buckets(points: &[Point], period: u64) -> Vec<Bucket> {
    let period = period.max(1);
    let mut out: Vec<Bucket> = Vec::new();
    for point in points {
        let start = point.at - point.at % period;
        match out.last_mut().filter(|b| b.start == start) {
            Some(bucket) => {
                bucket.count += point.count;
                bucket.sum += point.sum;
                bucket.min = bucket.min.min(point.min);
                bucket.max = bucket.max.max(point.max);
                bucket
                    .values
                    .push((point.sum / point.count.max(1.0), point.count));
            }
            None => out.push(Bucket {
                start,
                count: point.count,
                sum: point.sum,
                min: point.min,
                max: point.max,
                values: vec![(point.sum / point.count.max(1.0), point.count)],
            }),
        }
    }
    out
}

impl Bucket {
    /// A statistic by its name: `SampleCount`, `Sum`, `Average`,
    /// `Minimum`, `Maximum`, or a percentile like `p99` or `p99.9`. None
    /// for a name that isn't one.
    pub fn stat(&self, name: &str) -> Option<f64> {
        Some(match name {
            "SampleCount" => self.count,
            "Sum" => self.sum,
            "Average" => self.sum / self.count.max(f64::MIN_POSITIVE),
            "Minimum" => self.min,
            "Maximum" => self.max,
            _ => {
                let percent: f64 = name.strip_prefix('p')?.parse().ok()?;
                if !(0.0..=100.0).contains(&percent) {
                    return None;
                }
                self.percentile(percent)
            }
        })
    }

    fn percentile(&self, percent: f64) -> f64 {
        let mut values = self.values.clone();
        values.sort_by(|a, b| a.0.total_cmp(&b.0));
        let total: f64 = values.iter().map(|(_, w)| w).sum();
        let wanted = total * percent / 100.0;
        let mut seen = 0.0;
        for (value, weight) in &values {
            seen += weight;
            if seen >= wanted {
                return *value;
            }
        }
        values.last().map_or(0.0, |(v, _)| *v)
    }
}

/// Whether a statistic's name is one there is.
pub fn known(name: &str) -> bool {
    Bucket {
        count: 1.0,
        values: vec![(0.0, 1.0)],
        ..Bucket::default()
    }
    .stat(name)
    .is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(at: u64, value: f64) -> Point {
        Point {
            at,
            count: 1.0,
            sum: value,
            min: value,
            max: value,
        }
    }

    #[test]
    fn gathers_points_into_periods() {
        let points: Vec<Point> = (0..10).map(|i| point(60 + i * 10, i as f64)).collect();
        let b = buckets(&points, 60);
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].start, 60);
        assert_eq!(b[0].stat("SampleCount"), Some(6.0));
        assert_eq!(b[0].stat("Sum"), Some(15.0));
        assert_eq!(b[0].stat("Average"), Some(2.5));
        assert_eq!(b[1].stat("Maximum"), Some(9.0));
        assert_eq!(b[0].stat("p50"), Some(2.0));
        assert_eq!(b[0].stat("p100"), Some(5.0));
        assert_eq!(b[0].stat("Median"), None);
        assert!(known("p99.9") && !known("Total"));
    }
}
