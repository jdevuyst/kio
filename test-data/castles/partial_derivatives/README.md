# Partial derivatives

This program differentiates three fixed polynomials in `x` and `y`. It reads
no stdin. Each example prints the expression, both first derivatives and
the two orders of mixed differentiation. The first three lines show both
the tree form and the expansion with like terms collected.

- **Product** multiplies a cube by `xy - 2`. At `(1, 2)` that factor is
  zero, but the gradient is `(54, 27)`.
- **Composition** cubes `xy - 2` itself and adds a linear part. The same
  point now has gradient `(3, -1)` and mixed derivative zero.
- **Cancellation** subtracts every term of the binomial expansion from
  `(x + y)^2`. Only `(x - y)^0` remains. A zeroth power is the constant
  polynomial one, including where the base vanishes.

## Reading the checks

The two mixed partials agree when subtracting their expansions leaves
no terms. The point rows give the function value, gradient in `(x, y)`
order and mixed derivative. All agreement checks should print `true`.

The point checks evaluate the original tree separately. In each coordinate
the degree is at most four, so the weighted sum
`f(t-2) - 8f(t-1) + 8f(t+1) - f(t+2)` equals exactly `12f'(t)`.
Applying the formula in both directions gives 144 times the mixed
derivative. Comparing scaled integers keeps these checks exact.

## What this adds to the corpus

One polymorphic traversal of a recursive sum serves four purposes. It
builds derivative trees alongside their source subexpressions, prints
expressions with precedence, expands products into sparse polynomials,
and evaluates the original inputs numerically. The list library holds
terms in descending exponent order. Multiplication merges coefficients
as it generates each product, dropping a term whenever its coefficient
cancels. This lets two differently shaped trees be checked for polynomial
equality independently of the point samples.
