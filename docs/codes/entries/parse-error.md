# parse-error

Syntax the parser cannot read.

Start at the marked token. An unexpected closing brace can point back to a missing opening brace or an incomplete expression on the preceding line. For an invalid literal or identifier, the diagnostic describes the spelling the parser expected. Fix the earliest reported syntax error and check again.
