//! IPv4 address ranges (`10.0.0.0/16`): reading them, whether one holds
//! another, whether two overlap, and their addresses.

/// A range of IPv4 addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cidr {
    pub base: u32,
    pub prefix: u8,
}

impl Cidr {
    /// Reads `a.b.c.d/n`; the base must be the range's first address.
    pub fn parse(text: &str) -> Option<Self> {
        let (address, prefix) = text.split_once('/')?;
        let prefix: u8 = prefix.parse().ok()?;
        if prefix > 32 {
            return None;
        }
        let base = parse_address(address)?;
        let cidr = Self { base, prefix };
        (base & cidr.mask() == base).then_some(cidr)
    }

    fn mask(self) -> u32 {
        if self.prefix == 0 {
            0
        } else {
            u32::MAX << (32 - self.prefix)
        }
    }

    /// How many addresses it holds.
    pub fn size(self) -> u64 {
        1u64 << (32 - self.prefix)
    }

    pub fn contains(self, other: Cidr) -> bool {
        other.prefix >= self.prefix && other.base & self.mask() == self.base
    }

    pub fn overlaps(self, other: Cidr) -> bool {
        self.contains(other) || other.contains(self)
    }

    /// The address `n` places into it.
    pub fn address(self, n: u32) -> String {
        format_address(self.base.wrapping_add(n))
    }
}

pub fn parse_address(text: &str) -> Option<u32> {
    let parts: Vec<u8> = text
        .split('.')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    let [a, b, c, d] = parts[..] else { return None };
    Some(u32::from_be_bytes([a, b, c, d]))
}

pub fn format_address(address: u32) -> String {
    let [a, b, c, d] = address.to_be_bytes();
    format!("{a}.{b}.{c}.{d}")
}

impl std::fmt::Display for Cidr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", format_address(self.base), self.prefix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_compares_ranges() {
        let vpc = Cidr::parse("10.0.0.0/16").unwrap();
        let a = Cidr::parse("10.0.1.0/24").unwrap();
        let b = Cidr::parse("10.0.0.0/20").unwrap();
        assert!(vpc.contains(a) && vpc.contains(b) && !a.contains(vpc));
        assert!(a.overlaps(b) && !a.overlaps(Cidr::parse("10.0.16.0/24").unwrap()));
        assert!(!vpc.contains(Cidr::parse("10.1.0.0/24").unwrap()));
        assert_eq!(a.size(), 256);
        assert_eq!(a.address(4), "10.0.1.4");
        assert_eq!(vpc.to_string(), "10.0.0.0/16");
        assert_eq!(Cidr::parse("10.0.0.1/16"), None);
        assert_eq!(Cidr::parse("10.0.0.0/33"), None);
        assert_eq!(Cidr::parse("10.0.0/16"), None);
        assert_eq!(Cidr::parse("0.0.0.0/0").unwrap().size(), 1 << 32);
    }
}
