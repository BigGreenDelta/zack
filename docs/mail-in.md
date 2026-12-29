# Mails of customers

Your team has an address of its own for this. Two ways to use it:

- **You write to a customer:** put the address into the blind copy (Bcc). The mail then stands with everybody in To and Cc.
- **A customer wrote to you:** forward their mail to the address. It then stands with whoever wrote it, on the day they wrote it.

Somebody who is not in Zack yet is added. Your colleagues are not.

To get the address, open **Customers** and choose **⋯ › Send mails along**. That copies it. Keep it in blind copy, so that customers do not learn it. If it got around, an admin makes a new one, and the old one stops working.

## What counts

- You are a member of the team and send from the address you sign in with.
- Your mail provider signs your mails (DKIM), or the mail passes DMARC. Google Workspace and Microsoft 365 sign with your own domain only after somebody switched DKIM on there.
- Each mail counts once. Attachments are not kept, their names stand under the text.
- A mail stands with up to 50 people and shows up to 100 receivers. If more got it, the text says how many.
- Of a very long mail the beginning is kept. If its text cannot be read whole, the entry says so.
- Of a forwarded mail its own text is kept. If nothing is found under its header, the entry has the whole mail.
- A forwarded mail keeps its own day and time zone. If the day cannot be read for certain, it is the day you forwarded it.

Everything else is dropped, and nobody gets an answer.

## Switch it on

Whoever runs the server does this once, with an account at Resend:

1. In [Resend](https://resend.com/docs/dashboard/receiving/introduction), take the receiving domain that ends in `.resend.app`, or add a subdomain of your own such as `in.example.com` and its MX record. Never use a domain that already has mailboxes, because its mail would go to Resend.
2. Add a webhook for the event `email.received` with the URL `https://<your Zack>/hooks/mail/resend`, and copy its signing secret.
3. Add to `deploy/.env` and run `up.sh` again:

```sh
ZACK_MAIL_DOMAIN=in.example.com
ZACK_MAIL_WEBHOOK_SECRET=whsec_...
# Full access: a key that may only send cannot read a received mail.
RESEND_API_KEY=re_...
```
