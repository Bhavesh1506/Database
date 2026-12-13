# 0005 • Parse SQL before catalog binding

The hand-written lexer tracks zero-based UTF-8 byte offsets. SQL words are ASCII-folded to lowercase. Double quotes preserve identifiers, single quotes preserve text, and doubling either delimiter escapes it. Script splitting uses the same tokens. Each statement parser consumes its entire input, with an optional final semicolon.

Recursive descent follows the statement grammar. Pratt precedence handles expressions with left-associative binary operations. From low to high the tiers are OR, AND, prefix NOT, comparisons and IS NULL, addition and subtraction, multiplication/division/remainder and unary signs. Chained comparisons require parentheses. Per input, cap bytes at 1 MiB and tokens at 65536. Each expression permits 96 operand or prefix parse calls and nesting below 32. This bounds recursive work and stack depth.

Expr is generic over the column reference. The parser produces a Name without consulting the catalog. Binding replaces it with a slot in the concatenated source row. Table IDs come from the catalog. Joining tables extends the scope one source at a time. Type checking allows an untyped NULL in a typed position, rejects coercion and checks required values again through the row codec at execution. Grouped expressions can use aggregate results, constants and expressions composed of group keys.

Logical Query fields describe operators in evaluation order. This compact representation fits the supported left-deep inner joins. General subplans, a plan cache and a cost model would add state without serving this grammar. Rebind each statement immediately before execution.
