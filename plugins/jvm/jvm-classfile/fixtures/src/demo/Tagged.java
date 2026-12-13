package demo;

import java.lang.annotation.ElementType;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.lang.annotation.Target;

/** An annotation type with defaults of every kind. */
@Retention(RetentionPolicy.RUNTIME)
@Target({ElementType.TYPE, ElementType.METHOD})
public @interface Tagged {
    String value() default "none";
    int[] numbers() default {1, 2};
    Class<?> type() default Object.class;
    ElementType kind() default ElementType.FIELD;
    Retention nested() default @Retention(RetentionPolicy.CLASS);
    char letter() default 'x';
    boolean flag() default true;
}
