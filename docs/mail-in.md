# Mail into the CRM

Put the address of your team into the blind copy of a mail, and the mail appears on the people in To and Cc. An unknown person becomes a contact. Forward a mail you received to the same address, and it appears on whoever wrote it.

The address is a part of the settings of the CRM: `crm.setup` answers it as `settings.mail`, once the server can receive mail. Nobody can guess it. Keep it in blind copy, so that nobody else learns it. If it got around anyway, an admin gets a new one with `crm.save` and `{"settings": {"expected": "<rev of the settings>", "new_mail": true}}`, and the old one stops working.

## What counts

- The sender is a member of your team, by their email address.
- The domain of that address signed the mail (DKIM). Through Resend, a passing DMARC check counts as well. Google Workspace and Microsoft 365 sign with your own domain only after you switched DKIM on there.
- Each mail counts once. Attachments are not kept, their names stand under the text.

Everything else is dropped without an answer to the sender.

## Switch it on with Resend

1. In [Resend](https://resend.com/docs/dashboard/receiving/introduction), take the receiving domain that ends in `.resend.app`, or add a subdomain of your own such as `in.example.com` and its MX record. Do not point the MX record of a domain that already has mailboxes at Resend.
2. Add a webhook for the event `email.received` with the URL `https://<your Zack>/hooks/mail/resend`, and copy its signing secret.
3. Add to `deploy/.env` and run `up.sh` again:

```sh
ZACK_MAIL_DOMAIN=in.example.com
ZACK_MAIL_WEBHOOK_SECRET=whsec_...
# Full access: a key that may only send cannot read a received mail.
RESEND_API_KEY=re_...
```

## Or with your own mail server

Set `ZACK_MAIL_DOMAIN` and `ZACK_MAIL_SECRET` (a long random value) for Zack. Then let your mail server hand every mail for that address to Zack, the raw message as the body:

```sh
curl --fail --silent --data-binary @- \
  -H "Authorization: Bearer $ZACK_MAIL_SECRET" -H "Content-Type: message/rfc822" \
  "https://<your Zack>/hooks/mail?to=$RECIPIENT" || exit 75
```

`to` is whom the server got the mail for: a blind copy stands in no header. Exit status 75 tells a mail server to try again later. Zack takes mails of up to 25 MB and asks the name service of its own machine for the DKIM keys.
