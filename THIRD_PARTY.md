# Code tiers

Code source d'autres projets intégré (copié ou porté) dans ce dépôt, avec sa licence.
Les dépendances Cargo et npm ne sont pas listées ici : leurs licences sont dans leurs paquets.

## Méthodes implémentées depuis les articles (aucun code repris)

Le module `crates/core/src/edges/` n'intègre aucun code tiers. Il implémente, depuis leurs
publications seules :

- le détecteur de Canny/Devernay et son chaînage, d'après F. Devernay (INRIA RR-2724, 1995) et
  R. Grompone von Gioi & G. Randall (IPOL 2017) ; le code de référence, sous AGPL, n'a pas été lu ;
- l'effet de surface partielle, d'après A. Trujillo-Pino et al. (Image and Vision Computing, 2013) ;
- le détecteur de lignes de C. Steger (PAMI, 1998) ; le greffon ImageJ, sous GPL, n'a pas été lu.

`crates/core/src/num/special.rs` (erf, loi normale) est écrit pour ce projet à partir des
développements classiques (série entière et fraction continue).

## libm (Rust) — `crates/core/src/num/math/`

Fonctions transcendantes déterministes (`exp`, `ln`, `ln_1p`, `sin`, `cos`, `sin_cos`, `tan`,
`atan`, `atan2`, `asin`, `acos`, `cbrt`, `pow`, `hypot`) portées depuis la crate Rust
[`libm`](https://github.com/rust-lang/compiler-builtins/tree/master/libm) 0.2.16 (`cbrt` depuis
0.2.11), elle-même dérivée de musl libc, de FreeBSD msun et de fdlibm (Sun Microsystems).
Chaque fichier conserve l'en-tête de copyright de la fonction d'origine.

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

Notice des fonctions fdlibm (Sun Microsystems), reprise dans chaque fichier concerné :

```
Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.

Developed at SunSoft, a Sun Microsystems, Inc. business.
Permission to use, copy, modify, and distribute this
software is freely granted, provided that this notice
is preserved.
```
