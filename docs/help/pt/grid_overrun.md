# Sinal de excesso do limite

Opcional. O seu contador ou a automação da casa indica **ON** quando a potência contratada é ultrapassada, e **OFF** caso contrário. Só pode baixar a corrente.

Sem nenhum valor do contador acima do limite dentro do atraso, a carga desce para 6 A. Um carro de 7,4 kW chega aos 6 A ao fim de 23 segundos, no máximo, e 38 com um valor atrasado. Mantenha 15 segundos. 10 dá mais margem em 6 kVA (18 e 28 segundos).

A 6 A, o sinal só põe a carga em pausa quando não há valores recentes do contador, e, nesse caso, até o sinal desligar, mesmo que o contador volte logo.

Use o mesmo limite para o sinal e no Nova.

Envie o sinal com cada mensagem do contador, quer ligado quer desligado, nunca com um temporizador que repete o último estado. Um ON que não seja reenviado dura 15 minutos no máximo.

[Guia completo](../../pt/load-shedding.md#sinal-de-excesso-do-limite)
