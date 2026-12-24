---
title: "Plans, cards and billing"
description: "Go Paid, add, change or remove your team's card, set a spend limit, and find your receipts."
---

This page is about Floor's hosted service. A Floor you [run yourself](/docs/ship/self-host) counts usage but takes no payments.

A team is on **Free**, with a cap on each thing it uses, or on **Paid**: a base each month that includes far more, plus what you use past it. The console's **Billing** page has the prices next to what your team uses.

Only a team's owners see Billing and change it, signed in to the console. Everyone in the team sees **Usage**. Payments are handled by [Paddle](https://www.paddle.com): your card goes into Paddle's own form, and Floor only gets its brand, last four digits and expiry.

## Go Paid

1. Open **Billing** and choose **Go Paid**.
2. Pick a spend limit: the most your usage past what's included may cost in a month.
3. Pay with a card, Apple Pay or Google Pay. Your team is on Paid a few seconds later.

## Your card

Your team has one card, and the base and usage are both charged to it.

- **Change it:** Billing, then **Change card**. The new card replaces the old one. If a payment had failed, Paddle's form asks for that amount too.
- **Remove it:** Billing, then **Remove card**. Paid needs a card, so this moves your team to Free when the period ends. That period's usage is charged to the card then, and nothing after that. Until then, **Stay on Paid** takes it back.

### If Floor gave your team Paid

Your team has Paid with no bill, so it has no card either, and doesn't need one. To start paying for it yourself, choose **Add a card** on Billing. The base is charged that day and then every month, with usage from that day on. What you used on the days before isn't charged. If you leave Paid later, your team moves to Free: the Paid that Floor gave it doesn't come back.

## The spend limit

Owners get an email as usage nears the limit. At the limit everything keeps running for 7 days, then function calls and messages are slowed until the next period, or until you raise the limit. The base doesn't count toward it. Change it any time on Billing.

## Receipts

Each payment is on Billing, with its PDF from Paddle.

## From the API

An owner's access token can read billing (`GET /v1/team/billing`) and usage (`GET /v1/team/usage`), so an [AI tool](/docs/build/mcp) can answer questions about them. Changing what the team pays needs an owner in the console.
