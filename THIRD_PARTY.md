# Third-party code

Source code from other projects included (copied or ported) in this repository, with its license.
Cargo and npm dependencies are not listed here: their licenses ship with their packages.

## Methods implemented from the papers (no code taken)

The `crates/core/src/edges/` module contains no third-party code. It implements, from their
publications alone:

- the Canny/Devernay detector and its chaining, after F. Devernay (INRIA RR-2724, 1995) and
  R. Grompone von Gioi & G. Randall (IPOL 2017); the reference code, under the AGPL, was not read;
- the partial area effect, after A. Trujillo-Pino et al. (Image and Vision Computing, 2013);
- C. Steger's line detector (PAMI, 1998); the ImageJ plugin, under the GPL, was not read.

`crates/core/src/num/special.rs` (erf, normal distribution) is written for this project from the
classical expansions (power series and continued fraction). Added in P4: ln Γ by the Lanczos
approximation (g = 7, nine coefficients published by P. Godfrey, public-domain numerical values),
the binomial tail by recurrence, the normal quantile by the rational approximation of P. J. Acklam
(2003, published coefficients) refined by two Halley steps, and the Wilson–Hilferty χ² quantile
(1931).

The `crates/core/src/detect/` module (phase P4) contains no third-party code. It implements, from
the publications:

- a contrario validation of segments (A. Desolneux, L. Moisan, J.-M. Morel; LSD by
  R. Grompone von Gioi et al., IPOL 2012: the reference code, under the AGPL, was not read) and
  growth along the chains from EDLines (C. Akinlar & C. Topal, 2011);
- the Förstner operator (W. Förstner & E. Gülch, 1987);
- the *Hyper* circle fit (K. Al-Sharadqah & N. Chernov, 2009) with the characteristic polynomial
  and Newton's method from N. Chernov's book (*Circular and Linear Regression*, 2010), and the
  parametrization of N. Chernov & C. Lesort (2005);
- the direct ellipse fit of R. Halíř & J. Flusser (1998);
- D. Eberly's point–ellipse distance ("Distance from a Point to an Ellipse, an Ellipsoid,
  or a Hyperellipsoid", Geometric Tools; Boost license): the algorithm is rewritten from the
  document, without copying code;
- arc grouping after M. Fornaciari, A. Prati & R. Cucchiara (2014); the authors' code, which has
  no license, was not read;
- blobs by the normalized Laplacian and the determinant of the Hessian (T. Lindeberg, 1998).

## libm (Rust) — `crates/core/src/num/math/`

Deterministic transcendental functions (`exp`, `ln`, `ln_1p`, `sin`, `cos`, `sin_cos`, `tan`,
`atan`, `atan2`, `asin`, `acos`, `cbrt`, `pow`, `hypot`) ported from the Rust crate
[`libm`](https://github.com/rust-lang/compiler-builtins/tree/master/libm) 0.2.16 (`cbrt` from
0.2.11), itself derived from musl libc, FreeBSD msun and fdlibm (Sun Microsystems).
Each file keeps the copyright header of the original function.

```
rust-lang/libm as a whole is available for use under the MIT license:

------------------------------------------------------------------------------
Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
------------------------------------------------------------------------------

This Rust library contains the following copyrights:

    Copyright (c) 2018 Jorge Aparicio

Portions of this software are derived from third-party works licensed under
terms compatible with the above MIT license:

* musl libc https://www.musl-libc.org/. This library contains the following
  copyright:

      Copyright © 2005-2020 Rich Felker, et al.

The musl libc COPYRIGHT file also includes the following notice relevant to
math portions of the library:

------------------------------------------------------------------------------
Much of the math library code (src/math/* and src/complex/*) is
Copyright © 1993,2004 Sun Microsystems or
Copyright © 2003-2011 David Schultz or
Copyright © 2003-2009 Steven G. Kargl or
Copyright © 2003-2009 Bruce D. Evans or
Copyright © 2008 Stephen L. Moshier or
Copyright © 2017-2018 Arm Limited
and labelled as such in comments in the individual source files. All
have been licensed under extremely permissive terms.
------------------------------------------------------------------------------
```

Notice for the fdlibm functions (Sun Microsystems), reproduced in each file concerned:

```
Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.

Developed at SunSoft, a Sun Microsystems, Inc. business.
Permission to use, copy, modify, and distribute this
software is freely granted, provided that this notice
is preserved.
```
