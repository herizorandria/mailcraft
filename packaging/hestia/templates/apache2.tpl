# nginx, in front, serves MailCraft itself: nothing is answered here.
<VirtualHost %ip%:%web_port%>
    ServerName %domain_idn%
    ServerAlias %alias_idn%
    Redirect 404 /
</VirtualHost>
