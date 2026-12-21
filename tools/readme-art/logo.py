import sys
def logo(ink, accent):
    sw = 18
    letters = f'''
  <g fill="none" stroke="{ink}" stroke-width="{sw}" stroke-linecap="round" stroke-linejoin="round">
    <path d="M20 9 V100"/>
    <circle cx="48" cy="73" r="27"/>
    <circle cx="134" cy="73" r="27"/>
    <path d="M192 9 V100"/>
    <path d="M232 22 V88 Q232 100 244 100 H250"/>
    <path d="M216 46 H252"/>
  </g>
  <rect class="cursor" x="270" y="37" width="30" height="72" rx="3" fill="{accent}"/>'''
    return f'''<svg xmlns="http://www.w3.org/2000/svg" width="320" height="120" viewBox="0 -2 320 122" role="img" aria-label="bolt">
  <title>bolt</title>
  <style>
    .cursor {{ animation: blink 1.1s steps(1) infinite; }}
    @keyframes blink {{ 50% {{ opacity: 0; }} }}
    @media (prefers-reduced-motion: reduce) {{ .cursor {{ animation: none; }} }}
  </style>{letters}
</svg>
'''
open('logo-light.svg','w').write(logo('#17181c', '#e8b931'))
open('logo-dark.svg','w').write(logo('#e6edf3', '#e8b931'))
