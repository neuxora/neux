/// Safe recursive-descent arithmetic expression evaluator.
///
/// Supports:
/// - Binary operators: `+`, `-`, `*`, `/`, `%`, `^` (right-associative power)
/// - Unary `+` and `-`
/// - Parentheses `(...)`
/// - Integer and floating-point literals (e.g. `42`, `3.14`, `.5`)
/// - Optional trailing `=` (stripped automatically for Ask Xarr `2 + 2 =` UX)

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Caret,
    LParen,
    RParen,
}

fn tokenize(input: &str) -> Result<Vec<Token>, String> {
    let cleaned = input.trim().trim_end_matches('=').trim();
    if cleaned.is_empty() {
        return Err("empty expression".to_string());
    }

    let chars: Vec<char> = cleaned.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() || c == '.' {
            let start = i;
            let mut dot_count = 0;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                if chars[i] == '.' {
                    dot_count += 1;
                    if dot_count > 1 {
                        return Err("invalid number with multiple decimal points".to_string());
                    }
                }
                i += 1;
            }
            let num_str: String = chars[start..i].iter().collect();
            let value = num_str
                .parse::<f64>()
                .map_err(|_| format!("invalid number: {num_str}"))?;
            tokens.push(Token::Number(value));
            continue;
        }

        match c {
            '+' => tokens.push(Token::Plus),
            '-' => tokens.push(Token::Minus),
            '*' | '×' => tokens.push(Token::Star),
            '/' | '÷' => tokens.push(Token::Slash),
            '%' => tokens.push(Token::Percent),
            '^' => tokens.push(Token::Caret),
            '(' => tokens.push(Token::LParen),
            ')' => tokens.push(Token::RParen),
            other => return Err(format!("unexpected character: '{other}'")),
        }
        i += 1;
    }

    Ok(tokens)
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    depth: usize,
}

const MAX_DEPTH: usize = 64;

impl<'a> Parser<'a> {
    fn new(tokens: &'a [Token]) -> Self {
        Self {
            tokens,
            pos: 0,
            depth: 0,
        }
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<&Token> {
        let tok = self.tokens.get(self.pos);
        if tok.is_some() {
            self.pos += 1;
        }
        tok
    }

    // expr := term (('+' | '-') term)*
    fn parse_expr(&mut self) -> Result<f64, String> {
        let mut left = self.parse_term()?;
        while let Some(tok) = self.peek() {
            match tok {
                Token::Plus => {
                    self.next();
                    left += self.parse_term()?;
                }
                Token::Minus => {
                    self.next();
                    left -= self.parse_term()?;
                }
                _ => break,
            }
        }
        Ok(left)
    }

    // term := power (('*' | '/' | '%') power)*
    fn parse_term(&mut self) -> Result<f64, String> {
        let mut left = self.parse_power()?;
        while let Some(tok) = self.peek() {
            match tok {
                Token::Star => {
                    self.next();
                    left *= self.parse_power()?;
                }
                Token::Slash => {
                    self.next();
                    let right = self.parse_power()?;
                    if right == 0.0 {
                        return Err("division by zero".to_string());
                    }
                    left /= right;
                }
                Token::Percent => {
                    self.next();
                    let right = self.parse_power()?;
                    if right == 0.0 {
                        return Err("modulo by zero".to_string());
                    }
                    left %= right;
                }
                _ => break,
            }
        }
        Ok(left)
    }

    // power := unary ('^' power)?  (right-associative)
    fn parse_power(&mut self) -> Result<f64, String> {
        let base = self.parse_unary()?;
        if matches!(self.peek(), Some(Token::Caret)) {
            self.next();
            let exp = self.parse_power()?;
            let res = base.powf(exp);
            if !res.is_finite() {
                return Err("arithmetic overflow or undefined power".to_string());
            }
            return Ok(res);
        }
        Ok(base)
    }

    // unary := ('+' | '-') unary | primary
    fn parse_unary(&mut self) -> Result<f64, String> {
        if self.depth >= MAX_DEPTH {
            return Err("expression nesting too deep".to_string());
        }
        match self.peek() {
            Some(Token::Plus) => {
                self.next();
                self.depth += 1;
                let res = self.parse_unary();
                self.depth -= 1;
                res
            }
            Some(Token::Minus) => {
                self.next();
                self.depth += 1;
                let res = self.parse_unary().map(|v| -v);
                self.depth -= 1;
                res
            }
            _ => self.parse_primary(),
        }
    }

    // primary := NUMBER | '(' expr ')'
    fn parse_primary(&mut self) -> Result<f64, String> {
        match self.next() {
            Some(Token::Number(v)) => Ok(*v),
            Some(Token::LParen) => {
                if self.depth >= MAX_DEPTH {
                    return Err("parentheses nesting too deep".to_string());
                }
                self.depth += 1;
                let val = self.parse_expr()?;
                self.depth -= 1;
                match self.next() {
                    Some(Token::RParen) => Ok(val),
                    _ => Err("unmatched opening parenthesis".to_string()),
                }
            }
            Some(tok) => Err(format!("unexpected token: {tok:?}")),
            None => Err("unexpected end of expression".to_string()),
        }
    }
}

/// Evaluate a mathematical expression safely without eval/scripting.
pub fn evaluate_expression(expr: &str) -> Result<f64, String> {
    let tokens = tokenize(expr)?;
    let mut parser = Parser::new(&tokens);
    let value = parser.parse_expr()?;
    if parser.pos != tokens.len() {
        return Err("unexpected trailing tokens".to_string());
    }
    if !value.is_finite() {
        return Err("result is not a finite number".to_string());
    }
    // Normalize -0.0 to 0.0
    Ok(if value == 0.0 { 0.0 } else { value })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn precedence_and_parentheses() {
        assert_eq!(evaluate_expression("2 + 3 * 4").unwrap(), 14.0);
        assert_eq!(evaluate_expression("(2 + 3) * 4 =").unwrap(), 20.0);
        assert_eq!(evaluate_expression("10 - 3 - 2").unwrap(), 5.0);
        assert_eq!(evaluate_expression("17 % 5").unwrap(), 2.0);
    }

    #[test]
    fn power_right_associative_and_unary() {
        assert_eq!(evaluate_expression("2 ^ 3 ^ 2").unwrap(), 512.0);
        assert_eq!(evaluate_expression("-5 + 12").unwrap(), 7.0);
        assert_eq!(evaluate_expression("-(3 + 4) * 2").unwrap(), -14.0);
    }

    #[test]
    fn errors_handled_safely() {
        assert!(evaluate_expression("10 / 0").is_err());
        assert!(evaluate_expression("10 % 0").is_err());
        assert!(evaluate_expression("(2 + 3").is_err());
        assert!(evaluate_expression("2 + foo").is_err());
        assert!(evaluate_expression("").is_err());
    }
}
