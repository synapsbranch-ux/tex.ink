{{- define "texink.labels" -}}
app.kubernetes.io/name: texink
app.kubernetes.io/instance: {{ .Release.Name }}
app.kubernetes.io/version: {{ .Chart.AppVersion | quote }}
{{- end -}}
