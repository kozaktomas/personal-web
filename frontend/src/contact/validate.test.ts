import { describe, expect, it } from 'vitest';
import {
  type ContactFields,
  MSG_CAPTCHA_NOT_IN_RANGE,
  MSG_CAPTCHA_REQUIRED,
  MSG_CONTENT_REQUIRED,
  MSG_CONTENT_TOO_LONG,
  MSG_CONTENT_TOO_SHORT,
  MSG_EMAIL_INVALID,
  MSG_EMAIL_TOO_LONG,
  MSG_INVALID_INPUT,
  MSG_NAME_TOO_LONG,
  trim,
  validate,
} from './validate';

// The same cases as the server's unit tests in src/domain/validation.rs.
function input(name: string, email: string, content: string, answer: string): ContactFields {
  return { name, email, content, captcha_answer: answer };
}

function errors(fields: ContactFields): [string, string][] {
  return validate(fields).map((error) => [error.field, error.message]);
}

describe('validate', () => {
  it('accepts valid input with surrounding whitespace', () => {
    expect(validate(input('  Jan ', ' jan@example.com\t', '\n Hello there \n', ' 42 '))).toEqual([]);
  });

  it('treats name and e-mail as optional', () => {
    expect(validate(input('', '', 'Hello', '0'))).toEqual([]);
  });

  it('checks the message', () => {
    const only = (content: string): [string, string][] => errors(input('', '', content, '1'));
    expect(only('')).toEqual([['content', MSG_CONTENT_REQUIRED]]);
    expect(only('   \n ')).toEqual([['content', MSG_CONTENT_REQUIRED]]);
    expect(only('abcd')).toEqual([['content', MSG_CONTENT_TOO_SHORT]]);
    expect(only('x'.repeat(2001))).toEqual([['content', MSG_CONTENT_TOO_LONG]]);
    expect(only('x'.repeat(2000))).toEqual([]);
    expect(only('abcde')).toEqual([]);
    // Code points, not UTF-16 units: five astral characters are ten units but five characters.
    expect(only('ěščřž')).toEqual([]);
    expect(only('😀😀😀😀')).toEqual([['content', MSG_CONTENT_TOO_SHORT]]);
    expect(only('😀'.repeat(2000))).toEqual([]);
    expect(only('😀'.repeat(2001))).toEqual([['content', MSG_CONTENT_TOO_LONG]]);
    expect(only('line 1\nline 2')).toEqual([]);
  });

  it('checks the name', () => {
    const only = (name: string): [string, string][] => errors(input(name, '', 'Hello', '1'));
    expect(only('n'.repeat(201))).toEqual([['name', MSG_NAME_TOO_LONG]]);
    expect(only('ň'.repeat(200))).toEqual([]);
    expect(only('Jan\nNovák')).toEqual([['name', MSG_INVALID_INPUT]]);
    expect(only('Jan\u007f')).toEqual([['name', MSG_INVALID_INPUT]]);
    expect(only('Jan\u0000')).toEqual([['name', MSG_INVALID_INPUT]]);
    expect(only('Jan\u0085x')).toEqual([['name', MSG_INVALID_INPUT]]);
  });

  it('checks the e-mail', () => {
    const only = (email: string): [string, string][] => errors(input('', email, 'Hello', '1'));
    for (const bad of ['foo', 'a b@c.d', '@c.d', 'a@', 'a@b@c', '@', 'a@b c']) {
      expect(only(bad), bad).toEqual([['email', MSG_EMAIL_INVALID]]);
    }
    expect(only('a@b\nc')).toEqual([['email', MSG_INVALID_INPUT]]);
    expect(only(`${'a'.repeat(190)}@example.com`)).toEqual([['email', MSG_EMAIL_TOO_LONG]]);
    for (const good of ['a@b', 'jan.novak+web@example.com', 'žluťoučký@kůň.cz']) {
      expect(only(good), good).toEqual([]);
    }
  });

  it('checks the captcha answer', () => {
    const only = (answer: string): [string, string][] => errors(input('', '', 'Hello', answer));
    expect(only('')).toEqual([['captcha_answer', MSG_CAPTCHA_REQUIRED]]);
    expect(only('  ')).toEqual([['captcha_answer', MSG_CAPTCHA_REQUIRED]]);
    for (const bad of ['-1', '1000000', '12a', '+5', '1 2', '1.0', '1e3', '١٢', '99999999999999999999']) {
      expect(only(bad), bad).toEqual([['captcha_answer', MSG_CAPTCHA_NOT_IN_RANGE]]);
    }
    for (const good of ['0', '999999', '007', ' 31 ']) {
      expect(only(good), good).toEqual([]);
    }
  });

  it('collects all field errors in field order', () => {
    expect(errors(input('n'.repeat(201), 'foo', '', 'x'))).toEqual([
      ['name', MSG_NAME_TOO_LONG],
      ['email', MSG_EMAIL_INVALID],
      ['content', MSG_CONTENT_REQUIRED],
      ['captcha_answer', MSG_CAPTCHA_NOT_IN_RANGE],
    ]);
  });
});

describe('trim', () => {
  it('trims like Rust str::trim', () => {
    expect(trim('　\u0085 a b  \t')).toBe('a b');
    // U+FEFF is not Unicode White_Space: Rust keeps it, JavaScript's trim() would remove it.
    expect(trim('﻿a')).toBe('﻿a');
  });
});
