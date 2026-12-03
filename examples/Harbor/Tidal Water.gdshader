shader_type spatial;
render_mode cull_disabled;

uniform vec4 deep_color : source_color = vec4(0.14, 0.34, 0.36, 1.0);
uniform vec4 shallow_color : source_color = vec4(0.45, 0.68, 0.65, 1.0);

void fragment() {
    float ripple = sin(UV.x * 21.0 + TIME) * cos(UV.y * 15.0 - TIME * 0.7);
    ALBEDO = mix(deep_color.rgb, shallow_color.rgb, 0.45 + 0.20 * ripple);
    ROUGHNESS = 0.28;
}
