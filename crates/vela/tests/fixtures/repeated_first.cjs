'use strict';
// A pattern that starts with a repeated character, over long runs of it: in one pass.
const show = (value) => console.log(JSON.stringify(value));
const long = 'a'.repeat(100_000);
show([/a*b/.test(long), /a+b/.test(long), /a*$/.exec(long).index, /(a*)(b)/.exec(long), /a*b/.test(long + 'b'), long.search(/a+c/), (long + 'c').split(/a*c/).length]);
const text = 'aaab aaac xaaad bb aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaab ba';
for (const re of [/a*b/g, /a+b/g, /a+c/g, /(a*)(c|)/g]) show([re.source, text.match(re), text.replace(re, '-'), text.split(re)]);
for (const re of [/\w*d/g, /\s+x/g, /a*\b/g, /[ab]*c/g, /a*aab/g, /a*a*b/g, /b*a$/g]) show([re.source, text.match(re)]);
