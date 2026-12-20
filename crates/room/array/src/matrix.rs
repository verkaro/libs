//! Hermitian matrices, row by row: solved by Cholesky's method, and taken apart by Jacobi's. Both are
//! the textbook's. Only the lower half of what's given is read.

use crate::Complex;

/// A positive definite matrix as `L·Lᴴ`, ready to solve with.
pub struct Cholesky {
    n: usize,
    /// `L`, row by row, its upper half left as zeros. The diagonal is real.
    l: Vec<Complex<f64>>,
}

impl Cholesky {
    /// `a` with `load` added to its diagonal. None if that isn't positive definite, as far as `f64`
    /// can tell, or isn't finite.
    pub fn new(a: &[Complex<f64>], load: f64) -> Option<Cholesky> {
        let n = a.len().isqrt();
        assert_eq!(n * n, a.len(), "a matrix is square");
        let mut l = vec![Complex::new(0.0, 0.0); n * n];
        for i in 0..n {
            let (above, row) = l.split_at_mut(i * n);
            for j in 0..i {
                let other = &above[j * n..j * n + n];
                let sum: Complex<f64> = row[..j].iter().zip(other).map(|(x, y)| x * y.conj()).sum();
                row[j] = (a[i * n + j] - sum) / other[j].re;
            }
            let d = a[i * n + i].re + load - row[..i].iter().map(|x| x.norm_sqr()).sum::<f64>();
            if !(d > 0.0 && d.is_finite()) {
                return None;
            }
            row[i] = Complex::new(d.sqrt(), 0.0);
        }
        Some(Cholesky { n, l })
    }

    /// The `x` for which `L·x` is `b`: halfway there, and what makes noise of this covariance white.
    pub fn whiten(&self, b: &[Complex<f64>]) -> Vec<Complex<f64>> {
        let n = self.n;
        assert_eq!(b.len(), n);
        let mut x = b.to_vec();
        for i in 0..n {
            let row = &self.l[i * n..i * n + n];
            let sum: Complex<f64> = row[..i].iter().zip(&x).map(|(l, x)| l * x).sum();
            x[i] = (x[i] - sum) / row[i].re;
        }
        x
    }

    /// `L·x`, back from [`Cholesky::whiten`].
    pub fn colour(&self, x: &[Complex<f64>]) -> Vec<Complex<f64>> {
        assert_eq!(x.len(), self.n);
        self.l.chunks(self.n).map(|row| row.iter().zip(x).map(|(l, x)| l * x).sum()).collect()
    }

    /// The `x` for which the matrix times `x` is `b`.
    pub fn solve(&self, b: &[Complex<f64>]) -> Vec<Complex<f64>> {
        let n = self.n;
        let mut x = self.whiten(b);
        for i in (0..n).rev() {
            let row = &self.l[i * n..i * n + n];
            x[i] /= row[i].re;
            let (before, now) = x.split_at_mut(i);
            before.iter_mut().zip(row).for_each(|(x, l)| *x -= l.conj() * now[0]);
        }
        x
    }
}

/// A Hermitian matrix's eigenvalues, largest first, and the eigenvector of each, one long.
pub fn eigen(a: &[Complex<f64>]) -> Vec<(f64, Vec<Complex<f64>>)> {
    let n = a.len().isqrt();
    assert_eq!(n * n, a.len(), "a matrix is square");
    let zero = Complex::new(0.0, 0.0);
    let mut a = a.to_vec();
    for i in 0..n {
        a[i * n + i].im = 0.0;
        for j in 0..i {
            a[j * n + i] = a[i * n + j].conj();
        }
    }
    // The vectors, one a row, turned as the matrix's columns are.
    let mut v = vec![zero; n * n];
    (0..n).for_each(|i| v[i * n + i].re = 1.0);
    let all: f64 = a.iter().map(|x| x.norm_sqr()).sum();
    // Each sweep squares what's left off the diagonal, once it's small: ten are plenty.
    for _ in 0..40 {
        let off: f64 =
            (0..n).flat_map(|i| (0..i).map(move |j| (i, j))).map(|(i, j)| a[i * n + j].norm_sqr()).sum();
        if off <= 1e-32 * all {
            break;
        }
        for p in 0..n {
            for q in p + 1..n {
                let size = a[p * n + q].norm();
                if size == 0.0 {
                    continue;
                }
                // Turned so that it's real, then Jacobi's rotation, the smaller of the two.
                let e = a[p * n + q] / size;
                let tau = (a[q * n + q].re - a[p * n + p].re) / (2.0 * size);
                let t = tau.signum() / (tau.abs() + (1.0 + tau * tau).sqrt());
                let c = 1.0 / (1.0 + t * t).sqrt();
                let s = t * c;
                let turn = |x: Complex<f64>, y: Complex<f64>| (x * c - y * s, x * s + y * c);
                for k in 0..n {
                    let (x, y) = turn(a[k * n + p], a[k * n + q] * e.conj());
                    (a[k * n + p], a[k * n + q]) = (x, y);
                    let (x, y) = turn(v[p * n + k], v[q * n + k] * e.conj());
                    (v[p * n + k], v[q * n + k]) = (x, y);
                }
                for k in 0..n {
                    let (x, y) = turn(a[p * n + k], a[q * n + k] * e);
                    (a[p * n + k], a[q * n + k]) = (x, y);
                }
                (a[p * n + q], a[q * n + p]) = (zero, zero);
                a[p * n + p].im = 0.0;
                a[q * n + q].im = 0.0;
            }
        }
    }
    let mut out: Vec<_> = (0..n).map(|i| (a[i * n + i].re, v[i * n..i * n + n].to_vec())).collect();
    out.sort_by(|x, y| y.0.total_cmp(&x.0));
    out
}
