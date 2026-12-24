# MailCraft as webmail: without TLS there is only the way to the page with it, and what
# Let's Encrypt asks for (the include below).
server {
	listen      %ip%:@PORT@;
	server_name %domain_idn% %alias_idn%;
	access_log  /var/log/nginx/domains/%domain%.log combined;
	error_log   /var/log/nginx/domains/%domain%.error.log error;

	location / {
		return 301 https://$host$request_uri;
	}

	include %home%/%user%/conf/mail/%root_domain%/@SYSTEM@.conf_*;
}
