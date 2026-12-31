# Extended Adblock Syntax

*A German version of this guide is in [extended-syntax.de.md](extended-syntax.de.md).*

In addition to the three basic formats (bare domain, hosts file,
`||domain^`), JustDNS supports extended adblock rules with options.

These rules apply in **subscribed block lists**. Lists you keep by hand take
plain names only; a line with options is refused when you enter it there.

## Supported Options

### `$important`

Raises the priority of a block rule. An `$important` rule blocks even
when an exception (`@@`) exists.

```
||tracker.example^$important
```

### `@@` Exceptions

Overrides a block rule for a domain. Works inside block lists, not only
in the allow list.

```
@@||safe.example^
@@||cdn.example^$important
```

### `$dnstype`

Blocks only specific DNS query types. Separate multiple types with `|`.
Prefix with `~` to exclude types instead.

```
||example.com^$dnstype=AAAA
||tracker.com^$dnstype=A|AAAA
||example.com^$dnstype=~MX
```

Supported types: A, NS, CNAME, SOA, PTR, MX, TXT, AAAA, SRV, NAPTR,
DNSKEY, HTTPS, SVCB, ANY.

### `$denyallow`

Excludes domains from a block rule. Useful for broad rules with
individual exceptions.

```
||example.com^$denyallow=safe.example.com|cdn.example.com
```

### Combinations

Options can be combined:

```
||tracker.com^$important,dnstype=AAAA
@@||cdn.example^$dnstype=A
```

## Priority Order

1. `@@` rules with `$important` (highest)
2. Block rules with `$important`
3. `@@` exceptions
4. Normal block rules + domain lists
5. Allow list (lowest)

## Not Supported (Browser-Level)

The following options do not apply at DNS level and are ignored:

- Cosmetic filters (`##`, `#@#`)
- `$script`, `$image`, `$third-party` (HTTP level)
- Path-based rules (DNS resolves domains only)
